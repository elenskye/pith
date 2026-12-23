//! Agent 说明书和 Studio 技能墙。

use std::path::Path;

use rusqlite::Connection;
use serde::Serialize;
use tauri::State;

use crate::AppState;
use crate::harness::tools::TOOLS;
use crate::skills::{self, Skill};
use crate::notes::{self, EditError, LogEntry, Write};
use crate::studio::Studio;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Handbook {
    #[serde(rename = "loop")]
    pub stations: Vec<Station>,
    pub skills: Vec<SkillCard>,
    /// 对峙 Hook 开着（`agent.confront`，3.4.0 第 4 期）
    pub confront: bool,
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
    /// 调用名
    pub name: String,
    pub title: String,
    pub description: String,
    pub editable: bool,
    /// 开头写的图标（通用的十六枚之一；没写是空的，界面给默认的）
    pub icon: String,
    /// 「自己用」开着
    pub auto: bool,
    /// 正文（不带 `---` 头）
    pub body: String,
}

/// 一站：（id, 名字, [(种类, id)]）
type Stop = (&'static str, &'static str, &'static [(&'static str, &'static str)]);

/// 研究的循环五站：每站靠什么。tool 写 `TOOLS` 或 Pith 自有工具的名字，feature 是 App 的一块（`engine` 引擎的读工具）。
/// 「读」那一站另加装好的 `engine` 里读的工具（`*_read`）。
const LOOP: [Stop; 5] = [
    ("ask", "问", &[("tool", "ask_user")]),
    ("split", "拆", &[("tool", "update_plan")]),
    ("find", "找", &[("tool", "pith_search"), ("tool", "pith_library_search")]),
    ("read", "读", &[("tool", "pith_read_source"), ("feature", "engine")]),
    ("keep", "留", &[("tool", "pith_save_note"), ("tool", "pith_report_write")]),
];

fn feature_label(id: &str) -> &'static str {
    match id {
        "engine" => "engine",
        _ => "",
    }
}

fn skill_card(s: &Skill, manual: &[String]) -> SkillCard {
    SkillCard {
        name: s.name.clone(),
        title: s.title.clone(),
        description: s.description.clone(),
        editable: !is_native_skill(&s.name),
        icon: s.icon.clone(),
        auto: !manual.contains(&s.name),
        body: s.body.clone(),
    }
}

/// 说明书和技能墙取同一份数据。
fn from_db(c: &Connection, data: &Path) -> Handbook {
    let manual = skills::manual_in(c);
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
    let skills = skills::user_skills(&crate::studio::resolve(c, data).skills())
        .iter().map(|s| skill_card(s, &manual)).collect();
    Handbook { stations, skills, confront: crate::agent::confront_in(c) }
}

/// 整本说明书
pub fn build(state: &AppState) -> Result<Handbook, String> {
    state.with_db(|c| Ok(from_db(c, &state.paths.root)))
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

fn is_native_skill(folder: &str) -> bool {
    crate::reports::templates::native_skill(folder)
}

/// 启动时种入内置资源，换之前再核对磁盘。
fn write_seed_if(studio: &Studio, folder: &str, text: &str, still: impl FnOnce() -> Result<bool, String>) -> Result<bool, String> {
    if is_native_skill(folder) {
        return Err("原生模板的技能改不了。".into());
    }
    if folder.is_empty() || folder.contains(['/', '\\']) || folder == "." || folder == ".." {
        return Err("位置不对。".into());
    }
    let class = studio.skills();
    studio.check_decks_write(&class.join(folder))?;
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
    let fail = |e: String| {
        let _ = std::fs::remove_file(&tmp);
        e
    };
    std::fs::write(&tmp, text).map_err(|e| fail(format!("写不进去：{e}")))?;
    if !still().map_err(fail)? {
        let _ = std::fs::remove_file(&tmp);
        return Ok(false);
    }
    std::fs::rename(&tmp, dir.join("SKILL.md")).map_err(|e| fail(format!("写不进去：{e}")))?;
    crate::studio_watch::wrote(studio, &format!("Skills/{folder}/SKILL.md"), Some(crate::kb::index::sig(text)));
    Ok(true)
}

/// 自带技能提交过的各版内容（SHA-256，取自 git 历史到 6f6394e，3.3.0 发版 8bc277e 那几份都在里面）：
/// 老 Studio 没记种入时的哈希，磁盘上那份等于其中一版就当站主没改过。以后改了自带技能不用往这里加
const OLD_SKILLS: &[(&str, &str)] = &[
    ("pith-curate", "796a328641f79c0599678f341bb8b985121469cad72d0561a122e75f1ff1e4de"),
    ("pith-curate", "773208bba954c191a119b3bcbe6f37f4d8db65e431cd3a72e327bdb7e2d85118"),
    ("pith-curate", "600fa72f29295257052a5e1f9727640385c7d1e32625d098c206ac35c54dccf9"),
    ("pith-scripts", "70dfb244443047fa75e8ff8ef766d23d12081dc8abf2bca1539b92ea553f1f01"),
    ("pith-format", "1f6ed4209088ff478792dca37392482d2793cbc145e378cdb99ddfad809a33ba"),
    ("pith-format", "475f7d6cb78b82e515f556247ef09ba9042a7ac0169d30f9db706f9d2858f217"),
    ("pith-format", "7ec561b89ddbf49c8fb89932ffb490e648ed0728580318718649e7bdb57e7b29"),
    ("pith-maps", "1d68d026bb26198faae24a14a4fa60eb934c32fe56827a51be23f2f79a2f171d"),
    ("pith-maps", "53119b250d4a9eeba6dc571db33ff24d127ca9749ef9ad09e201834779889f60"),
    ("pith-maps", "d234a99f33b0f985e624df32af956f266027e3cbb3c7c1b7462b2cb557bd0a8c"),
    ("pith-maps", "120825d54fe700c1afdd4ac2bc84f14c561935208714b095efeaa7832379b63d"),
    ("pith-review", "7d3a8b54111a89d920afb7c5e4f140a250f6cdd6a6ebbf7de9cde0b629146a98"),
    ("pith-review", "245c8eb92fe2140a6e56a3097bc985a1b3b0f7451af56e25562c15e187509735"),
];

/// 磁盘上那份自带技能
#[derive(Debug, PartialEq)]
enum OnDisk {
    Missing,
    /// `SKILL.md` 去掉图标那一行以后的 SHA-256，和站主挑的图标：只换图标不算改过
    File(String, String),
    /// 软链接、同名文件、文件夹里没有 `SKILL.md`：站主的东西，不碰
    Other,
}

/// 种技能这一回要做的
#[derive(Debug, PartialEq)]
enum Seed {
    Keep,
    /// 只改记录（`None` 是没记内容的老写法）
    Note(Option<String>),
    /// 写成内置的那份
    Write,
}

/// 头里那一行 `icon:` 和拿掉它以后的整份；没有图标是 None
fn split_icon(text: &str) -> Option<(String, String)> {
    let head = head_of(text);
    let line = head.split_inclusive('\n').find(|l| l.starts_with("icon:"))?;
    let at = text.find(head)? + head.find(line)?;
    let icon = line["icon:".len()..].trim().to_string();
    (!icon.is_empty()).then(|| (icon, format!("{}{}", &text[..at], &text[at + line.len()..])))
}

/// 内置那份的 SHA-256，和 [`on_disk`] 一样不算图标那一行
fn plain_sha(content: &str) -> String {
    zotero_import::util::sha256_hex(split_icon(content).map_or(content.to_string(), |(_, rest)| rest).as_bytes())
}

fn on_disk(class: &Path, name: &str) -> Result<OnDisk, String> {
    use std::io::ErrorKind;
    let dir = class.join(name);
    match dir.symlink_metadata() {
        Ok(m) if m.is_dir() => {}
        Ok(_) => return Ok(OnDisk::Other),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(OnDisk::Missing),
        Err(e) => return Err(crate::common::err(e)),
    }
    let file = dir.join("SKILL.md");
    match file.symlink_metadata() {
        Ok(m) if m.is_file() => {
            let bytes = std::fs::read(&file).map_err(crate::common::err)?;
            let (icon, rest) = std::str::from_utf8(&bytes).ok().and_then(split_icon).unwrap_or_default();
            Ok(OnDisk::File(zotero_import::util::sha256_hex(if icon.is_empty() { &bytes } else { rest.as_bytes() }), icon))
        }
        Ok(_) => Ok(OnDisk::Other),
        // pith-format 的文件夹里还放着排版规范，只看 SKILL.md
        Err(e) if e.kind() == ErrorKind::NotFound && matches!(name, crate::format::store::SKILL_FOLDER | "pith-ppt") => Ok(OnDisk::Missing),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(OnDisk::Other),
        Err(e) => Err(crate::common::err(e)),
    }
}

/// 记下的那一条：`<Studio>|<名字>`（老写法，没记内容）或 `<Studio>|<名字>|<种入时的 SHA-256>`
fn seeded_entry<'a>(seeded: &'a [String], key: &str) -> Option<Option<&'a str>> {
    seeded.iter().find_map(|e| {
        if e == key {
            return Some(None);
        }
        let h = e.strip_prefix(key)?.strip_prefix('|')?;
        (h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())).then_some(Some(h))
    })
}

/// 站主没改过（等于种入时的，没记就看是不是以前哪一版内置的）而内置的变了就换新；改过的、删了的不动
fn seed_action(name: &str, builtin: &str, entry: Option<Option<&str>>, disk: &OnDisk) -> Seed {
    match (disk, entry) {
        (OnDisk::Other, None) => Seed::Note(None),
        (OnDisk::Missing, None) => Seed::Write,
        (OnDisk::Other | OnDisk::Missing, Some(_)) => Seed::Keep,
        (OnDisk::File(h, _), Some(Some(seeded))) if h == builtin && seeded == builtin => Seed::Keep,
        (OnDisk::File(h, _), _) if h == builtin => Seed::Note(Some(builtin.into())),
        (OnDisk::File(h, _), Some(Some(seeded))) if h == seeded => Seed::Write,
        (OnDisk::File(..), Some(Some(_))) => Seed::Keep,
        (OnDisk::File(h, _), _) if OLD_SKILLS.iter().any(|(n, old)| *n == name && old == h) => Seed::Write,
        (OnDisk::File(..), None) => Seed::Note(None),
        (OnDisk::File(..), Some(None)) => Seed::Keep,
    }
}

#[cfg(test)]
thread_local! {
    /// 测试用：种技能算完动作、换新之前调一次（模拟外部编辑器这时存了一下）
    pub(crate) static BEFORE_SEED_WRITE: std::cell::Cell<Option<SeedHook>> = std::cell::Cell::new(None);
}

#[cfg(test)]
pub(crate) type SeedHook = Box<dyn FnOnce(&Path)>;

/// 每个 Studio 种一次，站主既有的技能照原样留着；记下种入时的内容，站主没改过的跟着内置的换新版。
pub fn seed_skills(c: &Connection, studio: &Studio) -> Result<(), String> {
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
        ("pith-format", include_str!("../pith_tools/skills/pith-format.md")),
        ("pith-ppt", include_str!("../pith_tools/skills/pith-ppt.md")),
        ("pith-maps", include_str!("../pith_tools/skills/pith-maps.md")),
        ("pith-lab", include_str!("../pith_tools/skills/pith-lab.md")),
        ("pith-forms", include_str!("../pith_tools/skills/pith-forms.md")),
        (
            "pith-review",
            include_str!("../pith_tools/skills/pith-review.md"),
        ),
        ("pith-empirical", include_str!("../pith_tools/skills/pith-empirical.md")),
    ]
    .map(|(name, content)| (name, content, format!("{}|{name}", studio.root.display())));
    let read_seeded = || -> Result<Vec<String>, String> {
        match crate::metadata::setting(c, KEY)? {
            Some(value) => serde_json::from_str(&value).map_err(crate::common::err),
            None => Ok(Vec::new()),
        }
    };
    let class = studio.skills();
    let plan = |seeded: &[String]| -> Result<Vec<(Seed, OnDisk)>, String> {
        skills.iter().map(|(name, content, key)| {
            let builtin = plain_sha(content);
            let disk = on_disk(&class, name)?;
            Ok((seed_action(name, &builtin, seeded_entry(seeded, key), &disk), disk))
        }).collect()
    };
    let pref_key = format!("{}|pith-ppt/偏好.md", studio.root.display());
    let existing = read_seeded()?;
    if existing.contains(&pref_key) && plan(&existing)?.iter().all(|(a, _)| *a == Seed::Keep) {
        return Ok(());
    }
    let _guard = crate::notes::WriteGuard::take(studio)?;
    let mut seeded = read_seeded()?;
    if !class.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err("技能目录请用实际文件夹。".into());
    }
    let actions = plan(&seeded)?;
    for ((name, content, key), (action, seen)) in skills.iter().zip(actions) {
        let note = match action {
            Seed::Keep => continue,
            Seed::Note(h) => h,
            Seed::Write => {
                #[cfg(test)]
                BEFORE_SEED_WRITE.with(|hook| hook.take().map(|f| f(&class.join(name).join("SKILL.md"))));
                // 3.3.0 的 pith-format 是 0444：先放开再换，换完是平常的权限
                let file = class.join(name).join("SKILL.md");
                if let Some(m) = file.symlink_metadata().ok().filter(|m| m.is_file() && m.permissions().readonly()) {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(m.permissions().mode() | 0o200)).map_err(crate::common::err)?;
                }
                // 站主挑的图标留着
                let text = match &seen {
                    OnDisk::File(_, icon) if !icon.is_empty() => with_icon(content, icon).unwrap_or_else(|_| content.to_string()),
                    _ => content.to_string(),
                };
                // 外部编辑器不受 Studio 写锁约束：换之前现读一次，和算动作时看到的不一样就当站主改过，不换、记录照旧
                let still = || -> Result<bool, String> {
                    // 本来没有的：文件夹是写临时文件时刚建的，SKILL.md 还没有就算没变
                    let absent = || class.join(name).join("SKILL.md").symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
                    Ok(on_disk(&class, name)? == seen || (seen == OnDisk::Missing && absent()))
                };
                if !write_seed_if(studio, name, &text, still)? {
                    continue;
                }
                Some(plain_sha(content))
            }
        };
        seeded.retain(|e| e != key && !e.strip_prefix(key.as_str()).is_some_and(|rest| rest.starts_with('|')));
        seeded.push(match note {
            Some(h) => format!("{key}|{h}"),
            None => key.clone(),
        });
        let value = serde_json::to_string(&seeded).map_err(crate::common::err)?;
        crate::metadata::put_setting(c, KEY, Some(&value))?;
    }
    if !seeded.contains(&pref_key) {
        let dir = class.join("pith-ppt");
        if dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            use std::io::Write;
            let file = dir.join("偏好.md");
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&file) {
                Ok(mut file) => file.write_all(include_bytes!("../pith_tools/skills/pith-ppt-preferences.md")).map_err(crate::common::err)?,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(crate::common::err(e)),
            }
            seeded.push(pref_key);
            let value = serde_json::to_string(&seeded).map_err(crate::common::err)?;
            crate::metadata::put_setting(c, KEY, Some(&value))?;
        }
    }
    Ok(())
}

/// 改过的全文先读一遍：读得出、名字没变、正文不空、不超长
fn check(text: &str, name: &str) -> Result<(), String> {
    if text.len() as u64 > skills::SKILL_MAX {
        return Err(format!("太长了（最多 {} KB）。", skills::SKILL_MAX / 1024));
    }
    match skills::parse(text, name, None) {
        Some(s) if s.name == name && s.body.trim().is_empty() => Err("技能是空的。".into()),
        Some(s) if s.name == name => Ok(()),
        Some(_) => Err("名字不能改。".into()),
        None => Err("读不出这份技能：开头 --- 里的 name 不对。".into()),
    }
}

/// 新建的技能的 `---` 头：名字、一句话（正文第一段，和「复制一份」出来的一样写在头里）
fn new_head(name: &str, body: &str) -> String {
    let description = skills::parse(body, name, None).map(|s| s.description).unwrap_or_default();
    let quoted = description.replace('\\', "\\\\").replace('"', "\\\"");
    format!("---\nname: {name}\ndescription: \"{quoted}\"\n---\n")
}

/// 改站主的技能：有就换正文（`---` 头照旧），没有就新建一份（同名的文件夹已经在了不盖）
pub fn save_user(data: &Path, studio: &Studio, name: &str, body: &str, icon: Option<&str>) -> Result<(), String> {
    let _guard = notes::WriteGuard::take(studio)?;
    let (folder, mut text) = user_edit(studio, name, body)?;
    if let Some(icon) = icon {
        text = with_icon(&text, icon)?;
        check(&text, name.trim())?;
    }
    commit_skill(data, studio, name.trim(), &folder, SkillChange::Write(text), "pith", "").map(|_| ())
}

fn user_edit(studio: &Studio, name: &str, body: &str) -> Result<(String, String), String> {
    let name = name.trim();
    if is_native_skill(name) {
        return Err("原生模板的技能改不了。".into());
    }
    let class = studio.skills();
    let (folder, old) = match skills::user_skills(&class).into_iter().find(|s| s.name == name) {
        Some(s) => {
            let rel = s.path.ok_or("找不到这份技能的文件。")?;
            let file = class.join(&rel);
            let folder = file.parent().and_then(Path::file_name).map(|f| f.to_string_lossy().to_string()).ok_or("位置不对。")?;
            skill_target(studio, &folder)?;
            (folder, std::fs::read_to_string(&file).map_err(|e| format!("读不了：{e}"))?)
        }
        None if skills::valid_name(name) => {
            let existing = skill_target(studio, name)?;
            let dir = existing.parent().unwrap();
            if existing.symlink_metadata().is_ok() || (!matches!(name, crate::format::store::SKILL_FOLDER | "pith-ppt")
                && dir.symlink_metadata().is_ok() && std::fs::read_dir(dir).map_err(crate::common::err)?.next().is_some())
            {
                return Err(format!("已经有一份叫「{name}」的技能。"));
            }
            (name.to_string(), new_head(name, body))
        }
        None => return Err(format!("技能的名字「{name}」不行：只能用小写字母、数字和 -，最长 64 个。")),
    };
    let text = compose(&old, name, body);
    check(&text, name)?;
    Ok((folder, text))
}

/// 技能写入只认实际目录和文件，连同技能所在目录一起核对。
fn skill_target(studio: &Studio, folder: &str) -> Result<std::path::PathBuf, String> {
    let class = studio.skills();
    studio.check_decks_write(&class.join(folder))?;
    if !class.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err("技能目录请用实际文件夹。".into());
    }
    if is_native_skill(folder) {
        return Err("原生模板的技能改不了。".into());
    }
    let rel = format!("Skills/{folder}/SKILL.md");
    let path = studio.abs(&rel).filter(|_| crate::studio_index::visible(&rel) && !folder.contains('/')).ok_or("技能位置有误。")?;
    for (p, dir) in [(path.parent().unwrap(), true), (path.as_path(), false)] {
        match p.symlink_metadata() {
            Ok(m) if if dir { m.is_dir() } else { m.is_file() } => {}
            Ok(_) => return Err("请把技能放在实际文件夹和文件里。".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(crate::common::err(e)),
        }
    }
    Ok(path)
}

enum SkillChange {
    Write(String),
    /// `manual`：删之前是不是「自己用」，撤销时恢复
    Delete { manual: bool },
}

/// 调用方持有 Studio 写锁；设置和工具的技能改动共用同一条日志。
fn commit_skill(data: &Path, studio: &Studio, name: &str, folder: &str, change: SkillChange, client: &str, model: &str) -> Result<(String, Option<String>), String> {
    let (text, skill_manual) = match change {
        SkillChange::Write(text) => (Some(text), None),
        SkillChange::Delete { manual } => (None, Some(manual)),
    };
    let target = skill_target(studio, folder)?;
    let path = studio.rel(&target).ok_or("技能位置有误。")?;
    let old = match std::fs::read_to_string(&target) {
        Ok(old) => Some(old),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(crate::common::err(e)),
    };
    let deleted = text.is_none();
    if deleted && old.is_none() {
        return Err("这份技能不在了。".into());
    }
    if old == text {
        return Ok((path, None));
    }
    let entry = LogEntry { id: crate::common::new_uid()?, at: crate::text::now_iso(),
        action: if deleted { "delete" } else if old.is_some() { "update" } else { "save" }.into(), kind: "skill".into(), path: path.clone(),
        note: None, title: name.into(), client: client.into(), model: model.into(), deleted, skill_manual, round: None, undoes: None, merged: None, hashes: Default::default() };
    let log_id = entry.id.clone();
    let mut writes = vec![Write { expected: Some(old.clone()), old: old.map(|_| target.clone()), target: target.clone(), text }];
    let mut dirs = Vec::new();
    if deleted {
        let dir = target.parent().unwrap();
        if matches!(folder, crate::format::store::SKILL_FOLDER | "pith-ppt") {
            dirs.push(dir.to_path_buf());
        } else {
            // 技能的附属文件也要拍进同一回；拍不成就不删。
            for item in ignore::WalkBuilder::new(dir).standard_filters(false).build() {
                let item = item.map_err(crate::common::err)?;
                let p = item.into_path();
                if p == target { continue; }
                let meta = p.symlink_metadata().map_err(crate::common::err)?;
                if meta.is_dir() {
                    dirs.push(p);
                } else if meta.is_file() {
                    writes.push(Write { expected: None, old: Some(p.clone()), target: p, text: None });
                } else {
                    return Err("附属材料请用实际文件。".into());
                }
            }
        }
    }
    notes::commit_files(data, studio, &studio.skills(), &writes, entry, true)?;
    if deleted {
        dirs.sort_unstable_by(|a, b| b.cmp(a));
        for dir in dirs {
            let _ = std::fs::remove_dir(dir);
        }
    }
    Ok((path, Some(log_id)))
}

/// 工具保存额外要求完整的 YAML 头。
pub(crate) fn save_user_logged(data: &Path, studio: &Studio, name: &str, body: &str, client: &str, model: &str) -> Result<(String, Option<String>), EditError> {
    let (head, _) = notes::markdown::split_head(body).map_err(EditError::Rejected)?;
    let fields = notes::markdown::yaml(head).map_err(EditError::Rejected)?;
    if fields["name"].as_str() != Some(name) {
        return Err(EditError::Rejected("SKILL.md 的 YAML 头部须填写相同的 name。".into()));
    }
    let _guard = notes::WriteGuard::take(studio)?;
    skill_target(studio, name).map_err(EditError::Rejected)?;
    let (folder, text) = user_edit(studio, name, body).map_err(|reason| {
        if reason.starts_with("读不了：") { EditError::Failed(reason) } else { EditError::Rejected(reason) }
    })?;
    skill_target(studio, &folder).map_err(EditError::Rejected)?;
    Ok(commit_skill(data, studio, name, &folder, SkillChange::Write(text), client, model)?)
}

/// 新建一份站主的技能（说明书里的「＋」）：技能名整理（小写、空格和 `_` 换成 `-`）再校验；
/// 已经有同名的报错（不当成改那一份）。交回新的那一张
pub fn create_user(data: &Path, studio: &Studio, name: &str, body: &str, icon: Option<&str>) -> Result<SkillCard, String> {
    let _guard = crate::notes::WriteGuard::take(studio)?;
    let name: String = name.trim().to_lowercase().chars().map(|c| if c == ' ' || c == '_' { '-' } else { c }).collect();
    if is_native_skill(&name) {
        return Err("原生模板的技能改不了。".into());
    }
    if skills::user_skills(&studio.skills()).iter().any(|s| s.name == name) {
        return Err(format!("已经有一份叫「{name}」的技能。"));
    }
    let (folder, mut text) = user_edit(studio, &name, body)?;
    if let Some(icon) = icon {
        text = with_icon(&text, icon)?;
        check(&text, &name)?;
    }
    commit_skill(data, studio, &name, &folder, SkillChange::Write(text), "pith", "")?;
    skills::user_skills(&studio.skills()).iter().find(|s| s.name == name).map(|s| skill_card(s, &[])).ok_or_else(|| "存了，但读不回来。".into())
}

/// 换站主的一个技能的图标（`---` 头里的 `icon`；空的拿掉，界面给默认的）。正文、别的头照旧
pub fn set_icon(data: &Path, studio: &Studio, name: &str, icon: &str) -> Result<(), String> {
    if is_native_skill(name.trim()) {
        return Err("原生模板的技能改不了。".into());
    }
    let _guard = crate::notes::WriteGuard::take(studio)?;
    let s = skills::user_skills(&studio.skills()).into_iter().find(|s| s.name == name.trim()).ok_or("这份技能不在了。")?;
    let rel = s.path.ok_or("找不到这份技能的文件。")?;
    let file = studio.skills().join(&rel);
    let folder = file.parent().and_then(Path::file_name).map(|f| f.to_string_lossy().to_string()).ok_or("位置不对。")?;
    skill_target(studio, &folder)?;
    let old = std::fs::read_to_string(&file).map_err(|e| format!("读不了：{e}"))?;
    let text = with_icon(&old, icon)?;
    if text == old {
        return Ok(());
    }
    check(&text, &s.name)?;
    commit_skill(data, studio, &s.name, &folder, SkillChange::Write(text), "pith", "").map(|_| ())
}

fn with_icon(old: &str, icon: &str) -> Result<String, String> {
    let icon = icon.trim();
    if !icon.is_empty() && !skills::SYMBOLS.contains(&icon) {
        return Err(format!("没有「{icon}」这个图标。"));
    }
    // 没有 `---` 头（或头没闭合，读的时候整份都是正文）：拿掉图标就不用动；换图标在最前面补一个只有 icon 的头，原来的字原样留在后面
    let head = head_of(old);
    if head.is_empty() && icon.is_empty() {
        return Ok(old.into());
    }
    let rest = &old.trim_start_matches('\u{feff}')[head.len()..];
    let mut lines: Vec<&str> = if head.is_empty() { vec!["---", "---"] } else { head.trim_end().lines().collect() };
    lines.retain(|l| !l.starts_with("icon:"));
    let line = format!("icon: {icon}");
    if !icon.is_empty() {
        let at = lines.len() - 1;
        lines.insert(at, &line);
    }
    Ok(format!("{}\n{}", lines.join("\n"), if head.is_empty() { format!("\n{rest}") } else { rest.to_string() }))
}

/// 删站主的一个技能，保留排版规范和演示稿偏好。取掉「自己用」的设置。
pub fn delete_user(state: &AppState, name: &str) -> Result<(), String> {
    if is_native_skill(name.trim()) {
        return Err("原生模板的技能改不了。".into());
    }
    let studio = state.studio();
    let _guard = crate::notes::WriteGuard::take(&studio)?;
    let class = studio.skills();
    let s = skills::user_skills(&class).into_iter().find(|s| s.name == name.trim()).ok_or("这份技能不在了。")?;
    let rel = s.path.ok_or("找不到这份技能的文件。")?;
    let file = class.join(&rel);
    let dir = file.parent().ok_or("位置不对。")?;
    if dir.parent() != Some(class.as_path()) {
        return Err("位置不对。".into());
    }
    let folder = dir.file_name().and_then(|name| name.to_str()).ok_or("位置不对。")?;
    // 设置先拿掉（拿不掉就什么都不删）；文件删不了再把设置放回去。
    state.with_db(|c| {
        let manual = skills::manual_in(c).contains(&s.name);
        skills::set_auto_in(c, &s.name, true)?;
        let gone = commit_skill(&state.paths.root, &studio, &s.name, folder, SkillChange::Delete { manual }, "pith", "");
        if let Err(e) = gone {
            if manual {
                skills::set_auto_in(c, &s.name, false).map_err(|err| format!("删不了：{e}；「自己用」没恢复：{err}"))?;
            }
            return Err(format!("删不了：{e}"));
        }
        Ok(())
    })
}

// ---------- 命令 ----------

#[tauri::command]
pub fn agent_handbook(state: State<AppState>) -> Result<Handbook, String> {
    build(&state)
}

/// 新建或编辑 Studio 技能。
#[tauri::command(async)]
pub fn skill_save(state: State<AppState>, name: String, body: String, create: Option<bool>, icon: Option<String>) -> Result<(), String> {
    let (data, studio) = (&state.paths.root, state.studio());
    if create == Some(true) {
        create_user(data, &studio, &name, &body, icon.as_deref()).map(|_| ())
    } else {
        save_user(data, &studio, &name, &body, icon.as_deref())
    }
}

/// 换站主的一个技能的图标（通用的十六枚之一，空的拿掉）：只动 `---` 头里的 icon，正文照硬盘上的。交回整本说明书
#[tauri::command(async)]
pub fn skill_icon(state: State<AppState>, name: String, icon: String) -> Result<Handbook, String> {
    set_icon(&state.paths.root, &state.studio(), &name, &icon)?;
    build(&state)
}

/// 删站主的一个技能
#[tauri::command(async)]
pub fn skill_delete(state: State<AppState>, name: String) -> Result<Handbook, String> {
    delete_user(&state, &name)?;
    build(&state)
}

/// 站主的一个技能「自己决定用」开、关
#[tauri::command(async)]
pub fn skill_auto(state: State<AppState>, name: String, auto: bool) -> Result<Handbook, String> {
    let _guard = notes::WriteGuard::take(&state.studio())?;
    state.with_db(|c| skills::set_auto_in(c, &name, auto))?;
    build(&state)
}
