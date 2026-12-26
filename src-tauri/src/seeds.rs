//! 种进 Studio 的内置文件：没人改过的跟着新版，改过的、删掉的不动（`docs/decisions/agent.md`「Studio 技能」）。
//! 改过的脚本有了新版，新版放在旁边（`<文件>.new`），改名就换上。
//! 判断和写盘技能（`chat::handbook::seed_skills`）、脚本共用；脚本一个文件夹好几份，按文件记。

use std::io::ErrorKind;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

use rusqlite::Connection;

use crate::studio::Studio;

// ---------- 共用 ----------

/// 磁盘上那一份
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum OnDisk<'a> {
    Missing,
    /// 内容的 SHA-256
    File(&'a str),
    /// 软链接、文件夹：站主的东西，不碰
    Other,
}

/// 这一回要做的
#[derive(Debug, PartialEq)]
pub(crate) enum Seed {
    Keep,
    /// 只改记录（`None`：不是 Pith 种的，或没记内容的老写法）
    Note(Option<String>),
    /// 写成内置的那份
    Write,
}

/// 记下的那一条：`<Studio>|<名字>` 或 `<Studio>|<名字>|<种入时的 SHA-256>`
pub(crate) fn entry<'a>(seeded: &'a [String], key: &str) -> Option<Option<&'a str>> {
    seeded.iter().find_map(|e| {
        if e == key {
            return Some(None);
        }
        let h = e.strip_prefix(key)?.strip_prefix('|')?;
        (h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())).then_some(Some(h))
    })
}

fn forget(seeded: &mut Vec<String>, key: &str) {
    seeded.retain(|e| e != key && !e.strip_prefix(key).is_some_and(|rest| rest.starts_with('|')));
}

/// 换掉这一条的记录
pub(crate) fn note(seeded: &mut Vec<String>, key: &str, sha: Option<String>) {
    forget(seeded, key);
    seeded.push(match sha {
        Some(h) => format!("{key}|{h}"),
        None => key.into(),
    });
}

pub(crate) fn load(c: &Connection, setting: &str) -> Result<Vec<String>, String> {
    match crate::metadata::setting(c, setting)? {
        Some(value) => serde_json::from_str(&value).map_err(crate::common::err),
        None => Ok(Vec::new()),
    }
}

pub(crate) fn save(c: &Connection, setting: &str, seeded: &[String]) -> Result<(), String> {
    let value = serde_json::to_string(seeded).map_err(crate::common::err)?;
    crate::metadata::put_setting(c, setting, Some(&value))
}

/// 没改过（等于种入时的，没记就看 `released` 认不认得是以前哪一版）而内置的变了就换新；改过的、删了的不动
pub(crate) fn action(builtin: &str, entry: Option<Option<&str>>, disk: &OnDisk, released: impl Fn(&str) -> bool) -> Seed {
    match (disk, entry) {
        (OnDisk::Other, None) => Seed::Note(None),
        (OnDisk::Missing, None) => Seed::Write,
        (OnDisk::Other | OnDisk::Missing, Some(_)) => Seed::Keep,
        (OnDisk::File(h), Some(Some(seeded))) if *h == builtin && seeded == builtin => Seed::Keep,
        (OnDisk::File(h), _) if *h == builtin => Seed::Note(Some(builtin.into())),
        (OnDisk::File(h), Some(Some(seeded))) if *h == seeded => Seed::Write,
        (OnDisk::File(_), Some(Some(_))) => Seed::Keep,
        (OnDisk::File(h), _) if released(h) => Seed::Write,
        (OnDisk::File(_), None) => Seed::Note(None),
        (OnDisk::File(_), Some(None)) => Seed::Keep,
    }
}

#[cfg(test)]
thread_local! {
    /// 测试用：临时文件写好、换新之前调一次（模拟外部编辑器这时存了一下）
    pub(crate) static BEFORE_WRITE: std::cell::Cell<Option<Hook>> = std::cell::Cell::new(None);
}

#[cfg(test)]
pub(crate) type Hook = Box<dyn FnOnce(&Path)>;

/// 原子写 `<class>/<folder>/<file>`。外部编辑器不受 Studio 写锁约束，所以替换前用 `still` 再核对一次磁盘，变了就不写；
/// `fresh`（本来没有的）那一下已经有了就算没写。调用方持有 Studio 写锁
pub(crate) fn write_if(studio: &Studio, class: &Path, folder: &str, file: &str, text: &str, fresh: bool, still: impl FnOnce() -> Result<bool, String>) -> Result<bool, String> {
    if [folder, file].iter().any(|n| matches!(*n, "" | "." | "..") || n.contains(['/', '\\'])) {
        return Err("位置不对。".into());
    }
    studio.check_decks_write(&class.join(folder))?;
    std::fs::create_dir_all(class).map_err(|e| format!("建不了文件夹：{e}"))?;
    let real_class = class.canonicalize().map_err(|e| format!("建不了文件夹：{e}"))?;
    let dir = real_class.join(folder);
    if dir.is_symlink() || dir.join(file).is_symlink() {
        return Err(format!("{folder} 是个软链接，不写。"));
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("建不了文件夹：{e}"))?;
    if !dir.canonicalize().is_ok_and(|d| d.starts_with(&real_class)) {
        return Err("那个位置指到外面了，不写。".into());
    }
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let tmp = dir.join(format!(".{file}.pith-{}-{}.tmp", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp).map_err(|e| format!("写不进去：{e}"))?;
    let fail = |e: String| {
        let _ = std::fs::remove_file(&tmp);
        e
    };
    std::io::Write::write_all(&mut out, text.as_bytes()).map_err(|e| fail(format!("写不进去：{e}")))?;
    #[cfg(test)]
    BEFORE_WRITE.with(|hook| hook.take().map(|f| f(&dir.join(file))));
    if !still().map_err(fail)? {
        let _ = std::fs::remove_file(&tmp);
        return Ok(false);
    }
    if fresh {
        // 硬链接不盖已有的；磁盘格式不支持的照旧改名
        let done = match std::fs::hard_link(&tmp, dir.join(file)) {
            Ok(()) => Some(true),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => Some(false),
            Err(_) => None,
        };
        if let Some(done) = done {
            let _ = std::fs::remove_file(&tmp);
            return Ok(done);
        }
    }
    std::fs::rename(&tmp, dir.join(file)).map_err(|e| fail(format!("写不进去：{e}")))?;
    Ok(true)
}

/// [`write_if`] 起的名字：`.<文件>.pith-<进程号>-<第几个>.tmp`
fn is_temp(name: &str, file: &str) -> bool {
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    name.strip_prefix('.').and_then(|n| n.strip_prefix(file)).and_then(|n| n.strip_prefix(".pith-")).and_then(|n| n.strip_suffix(".tmp"))
        .and_then(|n| n.split_once('-')).is_some_and(|(pid, count)| number(pid) && number(count))
}

// ---------- 脚本 ----------

/// （文件夹, [(文件, 内容)]）；文件夹里不再分层
type Script<'a> = (&'a str, &'a [(&'a str, &'a str)]);

const SCRIPTS: &[Script] = &[(
    "text-audit",
    &[
        ("README.md", include_str!("../defaults/scripts/text-audit/README.md")),
        ("cnki.py", include_str!("../defaults/scripts/text-audit/cnki.py")),
        ("compare.py", include_str!("../defaults/scripts/text-audit/compare.py")),
        ("documents.py", include_str!("../defaults/scripts/text-audit/documents.py")),
        ("fanyu.py", include_str!("../defaults/scripts/text-audit/fanyu.py")),
        ("locate.py", include_str!("../defaults/scripts/text-audit/locate.py")),
        ("overlap.py", include_str!("../defaults/scripts/text-audit/overlap.py")),
        ("patterns.json", include_str!("../defaults/scripts/text-audit/patterns.json")),
        ("report.py", include_str!("../defaults/scripts/text-audit/report.py")),
        ("rounds.py", include_str!("../defaults/scripts/text-audit/rounds.py")),
        ("style.py", include_str!("../defaults/scripts/text-audit/style.py")),
        ("t2s.json", include_str!("../defaults/scripts/text-audit/t2s.json")),
        ("text_audit.py", include_str!("../defaults/scripts/text-audit/text_audit.py")),
    ],
)];

const SCRIPTS_KEY: &str = "scripts_seeded";

/// 改过的文件不动，它的新版放在旁边：`<文件>.new`
const NEW: &str = ".new";

/// 一步。`key` 是 `<Studio>|<文件夹>`（整个是站主自己的）或 `<Studio>|<文件夹>/<文件>`
enum Step<'a> {
    Note { key: String, sha: Option<String> },
    Write { key: String, folder: &'a str, file: String, text: &'a str, seen: Found },
    /// 新版去掉了的
    Remove { key: String, folder: &'a str, file: String, seen: Found },
}

/// [`OnDisk`] 带着自己的哈希
#[derive(Clone, Debug, PartialEq)]
enum Found {
    Missing,
    File(String),
    Other,
}

impl Found {
    fn view(&self) -> OnDisk<'_> {
        match self {
            Found::Missing => OnDisk::Missing,
            Found::File(h) => OnDisk::File(h),
            Found::Other => OnDisk::Other,
        }
    }
}

fn sha(bytes: &[u8]) -> String {
    zotero_import::util::sha256_hex(bytes)
}

fn find(path: &Path) -> Result<Found, String> {
    match path.symlink_metadata() {
        Ok(m) if m.is_file() => Ok(Found::File(sha(&std::fs::read(path).map_err(crate::common::err)?))),
        Ok(_) => Ok(Found::Other),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Found::Missing),
        Err(e) => Err(crate::common::err(e)),
    }
}

/// 换文件之前先记下要换成的那份：`<key>|+<SHA-256>`。换完没来得及记就退出的，下次磁盘上是它也当 Pith 种的
fn pending(key: &str, sha: &str) -> String {
    format!("{key}|+{sha}")
}

/// 这一份的记录；磁盘上正是换到一半的那份时，按它算
fn recorded<'a>(seeded: &'a [String], key: &str, seen: &'a Found) -> Option<Option<&'a str>> {
    match seen {
        Found::File(h) if seeded.contains(&pending(key, h)) => Some(Some(h)),
        _ => entry(seeded, key),
    }
}

/// 整个 Studio 挪了地方：旧位置没了、这里有一份和那边记的一样，就把记录带过来（删掉的才认得出）
fn follow_move(studio: &Studio, scripts: &[Script], seeded: &mut Vec<String>) -> Result<bool, String> {
    let mut moved = false;
    for (folder, _) in scripts {
        let base = format!("{}|{folder}", studio.root.display());
        let dir = studio.scripts().join(folder);
        if seeded.iter().any(|e| e.strip_prefix(base.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))) || !dir.is_dir() {
            continue;
        }
        let tail = format!("|{folder}/");
        let mut found = Vec::new();
        for (root, rest) in seeded.iter().filter_map(|e| e.split_once(&tail)) {
            let Some((file, h)) = rest.split_once('|') else { continue };
            if !Path::new(root).exists() && find(&dir.join(file))? == Found::File(h.trim_start_matches('+').into()) {
                found = seeded.iter().filter_map(|e| e.strip_prefix(root)?.strip_prefix(&tail)).map(|rest| format!("{base}/{rest}")).collect();
            }
        }
        moved |= !found.is_empty();
        seeded.extend(found);
    }
    Ok(moved)
}

/// 文件夹里除了 Pith 没写完的临时文件和 Finder 的记录，什么都没有
fn untouched(dir: &Path, files: &[(&str, &str)]) -> Result<bool, String> {
    for item in std::fs::read_dir(dir).map_err(crate::common::err)? {
        let name = item.map_err(crate::common::err)?.file_name().to_string_lossy().into_owned();
        if name != ".DS_Store" && !files.iter().any(|(file, _)| is_temp(&name, file)) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn plan<'a>(studio: &Studio, scripts: &[Script<'a>], seeded: &[String]) -> Result<Vec<Step<'a>>, String> {
    let mut steps = Vec::new();
    for &(folder, files) in scripts {
        let base = format!("{}|{folder}", studio.root.display());
        if entry(seeded, &base).is_some() {
            continue;
        }
        let known: Vec<(&str, Option<&str>)> = seeded.iter()
            .filter_map(|e| e.strip_prefix(base.as_str())?.strip_prefix('/'))
            .map(|rest| rest.split_once('|').map_or((rest, None), |(file, h)| (file, Some(h))))
            .filter(|(_, h)| !h.is_some_and(|h| h.starts_with('+')))
            .collect();
        let dir = studio.scripts().join(folder);
        let there = match dir.symlink_metadata() {
            Ok(m) if m.is_dir() => true,
            Err(e) if e.kind() == ErrorKind::NotFound => false,
            Err(e) => return Err(crate::common::err(e)),
            Ok(_) => {
                if known.is_empty() {
                    steps.push(Step::Note { key: base, sha: None });
                }
                continue;
            }
        };
        let found = files.iter().map(|(file, _)| find(&dir.join(file))).collect::<Result<Vec<_>, _>>()?;
        if known.is_empty() {
            // 有一份和内置的一模一样：Pith 种过、没来得及记，或者库换过
            let same = |((file, text), f): (&(&str, &str), &Found)| f.view() == OnDisk::File(&sha(text.as_bytes())) || recorded(seeded, &format!("{base}/{file}"), f).is_some();
            let ours = !there || files.iter().zip(&found).any(same) || untouched(&dir, files)?;
            if !ours {
                steps.push(Step::Note { key: base, sha: None });
                continue;
            }
        } else {
            // 整个删掉的（或里面种过的一份都不剩）：新版多出来的文件也不补
            let mut left = false;
            for (file, _) in known.iter().filter(|(file, _)| !file.ends_with(NEW)) {
                left |= there && find(&dir.join(file))? != Found::Missing;
            }
            if !left {
                continue;
            }
        }
        let mut beside = Vec::new();
        for (&(file, text), seen) in files.iter().zip(found) {
            let (key, builtin) = (format!("{base}/{file}"), sha(text.as_bytes()));
            let was = recorded(seeded, &key, &seen);
            let action = action(&builtin, was, &seen.view(), |_| false);
            let changed = matches!(&seen, Found::File(h) if *h != builtin) && action != Seed::Write;
            // 改的就是最新这版的，没有更新的可放；原文件删了的，旁边那份先留着，可能正要改名
            if (changed && was != Some(Some(&builtin))) || seen == Found::Missing {
                beside.push(format!("{file}{NEW}"));
            }
            if changed && was != Some(Some(&builtin)) {
                let (file, key) = (format!("{file}{NEW}"), format!("{key}{NEW}"));
                let seen = find(&dir.join(&file))?;
                let step = match (&seen, recorded(seeded, &key, &seen)) {
                    // 删掉的是上一版的
                    (Found::Missing, Some(Some(was))) if was != builtin => Seed::Write,
                    (_, was) => self::action(&builtin, was, &seen.view(), |_| false),
                };
                match step {
                    Seed::Keep => {}
                    Seed::Note(sha) => steps.push(Step::Note { key, sha }),
                    Seed::Write => steps.push(Step::Write { key, folder, file, text, seen }),
                }
            }
            match action {
                Seed::Keep => {}
                Seed::Note(sha) => steps.push(Step::Note { key, sha }),
                Seed::Write => steps.push(Step::Write { key, folder, file: file.into(), text, seen }),
            }
        }
        // 新版去掉的、旁边用不着了的：没改过的删；改过的、站主删了的连记录一起留着，以后又加回来也不种
        for (file, _) in known.into_iter().filter(|(file, _)| !files.iter().any(|(f, _)| f == file) && !beside.iter().any(|f| f == file)) {
            let key = format!("{base}/{file}");
            let seen = find(&dir.join(file))?;
            if matches!((&seen, recorded(seeded, &key, &seen)), (Found::File(h), Some(Some(was))) if h == was) {
                steps.push(Step::Remove { key, folder, file: file.into(), seen });
            }
        }
    }
    Ok(steps)
}

/// 每个 Studio 种一次内置脚本，以后按文件跟新版。拿 Studio 写锁，调用者不能持有主库锁
pub fn seed_scripts(c: &Connection, studio: &Studio) -> Result<(), String> {
    seed(c, studio, SCRIPTS)
}

fn seed(c: &Connection, studio: &Studio, scripts: &[Script]) -> Result<(), String> {
    let class = studio.scripts();
    let real = || match class.symlink_metadata() {
        Ok(m) if m.is_dir() => Ok(()),
        _ => Err("Scripts 请用实际文件夹。".to_string()),
    };
    real()?;
    let mut seeded = load(c, SCRIPTS_KEY)?;
    if !follow_move(studio, scripts, &mut seeded)? && plan(studio, scripts, &seeded)?.is_empty() {
        return Ok(());
    }
    let _guard = crate::notes::WriteGuard::take(studio)?;
    real()?;
    seeded = load(c, SCRIPTS_KEY)?;
    if follow_move(studio, scripts, &mut seeded)? {
        save(c, SCRIPTS_KEY, &seeded)?;
    }
    for step in plan(studio, scripts, &seeded)? {
        match step {
            Step::Note { key, sha } => note(&mut seeded, &key, sha),
            Step::Write { key, folder, file, text, seen } => {
                let dir = class.join(folder);
                // 上次写到一半退出留下的
                for left in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                    if is_temp(&left.file_name().to_string_lossy(), &file) {
                        let _ = std::fs::remove_file(left.path());
                    }
                }
                seeded.push(pending(&key, &sha(text.as_bytes())));
                save(c, SCRIPTS_KEY, &seeded)?;
                if !write_if(studio, &class, folder, &file, text, seen == Found::Missing, || Ok(find(&dir.join(&file))? == seen))? {
                    continue;
                }
                note(&mut seeded, &key, Some(sha(text.as_bytes())));
            }
            Step::Remove { key, folder, file, seen } => {
                let path = class.join(folder).join(file);
                if find(&path)? != seen {
                    continue;
                }
                std::fs::remove_file(&path).map_err(crate::common::err)?;
                forget(&mut seeded, &key);
            }
        }
        // 一份一记：半途失败下次从没做的接着来
        save(c, SCRIPTS_KEY, &seeded)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::{TempDir, memory_db, temp_dir};
    use std::path::PathBuf;

    const V1: &[Script] = &[("demo", &[("README.md", "说明一"), ("main.py", "一"), ("words.json", "[1]")])];
    const V2: &[Script] = &[("demo", &[("README.md", "说明一"), ("extra.py", "新"), ("main.py", "二"), ("words.json", "[2]")])];
    /// 比 V2 少了 words.json 和 extra.py
    const V3: &[Script] = &[("demo", &[("README.md", "说明一"), ("main.py", "三")])];

    struct Bench {
        c: Connection,
        studio: Studio,
        dir: TempDir,
    }

    impl Bench {
        fn new(name: &str) -> Self {
            let dir = temp_dir(name);
            let studio = Studio::new(dir.join("Studio"));
            studio.ensure().unwrap();
            Bench { c: memory_db(), studio, dir }
        }
        fn seed(&self, scripts: &[Script]) {
            seed(&self.c, &self.studio, scripts).unwrap();
        }
        fn path(&self, file: &str) -> PathBuf {
            self.studio.scripts().join("demo").join(file)
        }
        fn put(&self, file: &str, text: &str) {
            std::fs::create_dir_all(self.path("")).unwrap();
            std::fs::write(self.path(file), text).unwrap();
        }
        fn read(&self, file: &str) -> Option<String> {
            std::fs::read_to_string(self.path(file)).ok()
        }
        /// 文件夹里有什么（连隐藏的）
        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = std::fs::read_dir(self.path("")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        }
    }

    #[test]
    fn untouched_files_follow_the_builtin() {
        let b = Bench::new("seeds-follow");
        b.seed(V1);
        assert_eq!(b.names(), ["README.md", "main.py", "words.json"]);
        assert_eq!(b.read("main.py").unwrap(), "一");
        b.seed(V2);
        assert_eq!(b.names(), ["README.md", "extra.py", "main.py", "words.json"]);
        assert_eq!((b.read("main.py").unwrap(), b.read("words.json").unwrap(), b.read("extra.py").unwrap()), ("二".into(), "[2]".into(), "新".into()));
        b.seed(V3);
        assert_eq!(b.names(), ["README.md", "main.py"]);
        assert_eq!(b.read("main.py").unwrap(), "三");
        // 去掉过的又加回来：照样种
        b.seed(V2);
        assert_eq!(b.read("extra.py").unwrap(), "新");
    }

    #[test]
    fn changed_files_are_kept_and_the_rest_still_follow() {
        let b = Bench::new("seeds-changed");
        b.seed(V1);
        b.put("words.json", "[\"我的\"]");
        b.put("mine.py", "自己加的");
        b.seed(V2);
        assert_eq!((b.read("words.json").unwrap(), b.read("main.py").unwrap()), ("[\"我的\"]".into(), "二".into()));
        // 新版不要它了，改过的也留着；没改过的删掉
        b.seed(V3);
        assert_eq!(b.names(), ["README.md", "main.py", "mine.py", "words.json"]);
        assert_eq!(b.read("words.json").unwrap(), "[\"我的\"]");
        // 又加回来也不盖
        b.seed(V2);
        assert_eq!(b.read("words.json").unwrap(), "[\"我的\"]");
    }

    /// 改过的不动，新版放在旁边跟着换；换上了、改回来了就收走
    #[test]
    fn the_new_version_waits_beside_a_changed_file() {
        let b = Bench::new("seeds-beside");
        b.seed(V1);
        b.put("main.py", "我的");
        b.seed(V1);
        assert_eq!(b.names(), ["README.md", "main.py", "words.json"], "改的就是最新这版的，不用放");
        for (version, text) in [(V2, "二"), (V2, "二"), (V3, "三")] {
            b.seed(version);
            assert_eq!((b.read("main.py").unwrap(), b.read("main.py.new").unwrap()), ("我的".into(), text.into()));
        }
        // 改名换上：以后照样跟新版
        std::fs::rename(b.path("main.py.new"), b.path("main.py")).unwrap();
        b.seed(V3);
        assert_eq!(b.names(), ["README.md", "main.py"]);
        b.seed(V2);
        assert_eq!((b.read("main.py").unwrap(), b.read("main.py.new")), ("二".into(), None));

        // 照着抄过去的，旁边那份收走；自己改过的那份不收
        b.put("main.py", "我的");
        b.seed(V3);
        b.put("main.py", "三");
        b.seed(V3);
        assert_eq!(b.names(), ["README.md", "main.py"]);
        b.put("main.py", "我的");
        b.seed(V2);
        b.put("main.py.new", "在新版上改");
        b.seed(V3);
        assert_eq!(b.read("main.py.new").unwrap(), "在新版上改");
        b.put("main.py", "三");
        b.seed(V3);
        assert_eq!(b.read("main.py.new").unwrap(), "在新版上改");
    }

    #[test]
    fn a_new_version_the_owner_threw_away_is_not_put_back() {
        let b = Bench::new("seeds-beside-deleted");
        b.seed(V1);
        b.put("main.py", "我的");
        b.seed(V2);
        std::fs::remove_file(b.path("main.py.new")).unwrap();
        b.seed(V2);
        assert_eq!(b.read("main.py.new"), None);
        // 又出了一版才再放
        b.seed(V3);
        assert_eq!(b.read("main.py.new").unwrap(), "三");
        // 先删旧的、再改名：中间启动一次，旁边那份还在，删掉的也不补
        std::fs::remove_file(b.path("main.py")).unwrap();
        b.seed(V3);
        assert_eq!((b.read("main.py"), b.read("main.py.new").unwrap()), (None, "三".into()));
        // 只剩旁边那份也算整个删掉了
        std::fs::remove_file(b.path("README.md")).unwrap();
        b.seed(V2);
        assert_eq!(b.names(), ["main.py.new"]);
        // 站主自己的同名文件不盖
        let b = Bench::new("seeds-beside-mine");
        b.seed(V1);
        b.put("main.py", "我的");
        b.put("main.py.new", "也是我的");
        b.seed(V2);
        b.seed(V3);
        assert_eq!(b.read("main.py.new").unwrap(), "也是我的");
    }

    #[test]
    fn deleted_files_and_folders_stay_deleted() {
        let b = Bench::new("seeds-deleted");
        b.seed(V1);
        std::fs::remove_file(b.path("words.json")).unwrap();
        b.seed(V1);
        b.seed(V2);
        assert_eq!(b.names(), ["README.md", "extra.py", "main.py"]);
        std::fs::remove_dir_all(b.path("")).unwrap();
        b.seed(V1);
        b.seed(V2);
        assert!(!b.path("").exists(), "新版多出来的文件也不把文件夹带回来");
        // 只剩空文件夹也算删了
        std::fs::create_dir(b.path("")).unwrap();
        b.seed(V2);
        assert!(b.names().is_empty());
    }

    #[test]
    fn a_folder_of_the_same_name_is_left_alone() {
        let b = Bench::new("seeds-same-name");
        b.put("main.py", "站主自己的");
        b.seed(V1);
        b.seed(V2);
        assert_eq!(b.names(), ["main.py"]);
        assert_eq!(b.read("main.py").unwrap(), "站主自己的");
        // 挪走以后也不补种
        std::fs::remove_dir_all(b.path("")).unwrap();
        b.seed(V2);
        assert!(!b.path("").exists());

        // 同名的是文件、是软链接
        for link in [false, true] {
            let b = Bench::new("seeds-same-name-odd");
            let outside = b.dir.join("outside");
            std::fs::create_dir(&outside).unwrap();
            let at = b.studio.scripts().join("demo");
            if link {
                std::os::unix::fs::symlink(&outside, &at).unwrap();
            } else {
                std::fs::write(&at, "文件").unwrap();
            }
            b.seed(V1);
            assert_eq!(at.symlink_metadata().unwrap().is_symlink(), link);
            assert!(!at.symlink_metadata().unwrap().is_dir());
            assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
        }
    }

    #[test]
    fn links_are_never_followed() {
        let b = Bench::new("seeds-links");
        b.seed(V1);
        let outside = b.dir.join("outside.py");
        std::fs::write(&outside, "一").unwrap();
        std::fs::remove_file(b.path("main.py")).unwrap();
        std::os::unix::fs::symlink(&outside, b.path("main.py")).unwrap();
        b.seed(V2);
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "一");
        assert!(b.path("main.py").symlink_metadata().unwrap().is_symlink());

        // Scripts 自己是软链接：整个不写
        let b = Bench::new("seeds-links-class");
        let elsewhere = b.dir.join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::remove_dir(b.studio.scripts()).unwrap();
        std::os::unix::fs::symlink(&elsewhere, b.studio.scripts()).unwrap();
        assert!(seed(&b.c, &b.studio, V1).unwrap_err().contains("实际文件夹"));
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
    }

    /// 算完、换新之前外部编辑器存了一下：不盖，下次也当站主改过的
    #[test]
    fn a_save_between_plan_and_replace_is_kept() {
        let b = Bench::new("seeds-race");
        b.seed(V1);
        let target = b.path("main.py").canonicalize().unwrap();
        BEFORE_WRITE.with(|hook| hook.set(Some(Box::new(move |_| std::fs::write(&target, "刚存的").unwrap()))));
        // V2 里先写 extra.py，再写 main.py
        b.seed(V2);
        assert_eq!(b.read("main.py").unwrap(), "刚存的");
        b.seed(V2);
        assert_eq!(b.names(), ["README.md", "extra.py", "main.py", "main.py.new", "words.json"], "临时文件删了");
        assert_eq!((b.read("main.py").unwrap(), b.read("words.json").unwrap()), ("刚存的".into(), "[2]".into()));
    }

    /// 写到一半退出：没记上的认回来，没写的补上，留下的临时文件清掉
    #[test]
    fn an_interrupted_first_seed_is_finished() {
        let b = Bench::new("seeds-interrupted");
        b.put("README.md", "说明一");
        b.put(".main.py.pith-1-0.tmp", "半");
        b.seed(V1);
        assert_eq!(b.names(), ["README.md", "main.py", "words.json"]);
        b.seed(V2);
        assert_eq!(b.read("main.py").unwrap(), "二");

        let b = Bench::new("seeds-interrupted-empty");
        b.put(".README.md.pith-1-0.tmp", "半");
        b.seed(V1);
        assert_eq!(b.names(), ["README.md", "main.py", "words.json"]);
    }

    /// 只清自己写到一半的，名字像的不动
    #[test]
    fn only_our_own_leftovers_are_cleared() {
        let b = Bench::new("seeds-leftovers");
        b.seed(V1);
        for name in [".main.py.pith-backup.tmp", ".main.py.pith-1.tmp", ".main.py.pith-1-b.tmp", ".main.py.pith-1-2.tmp"] {
            b.put(name, "x");
        }
        b.seed(V2);
        assert_eq!(b.names(), [".main.py.pith-1-b.tmp", ".main.py.pith-1.tmp", ".main.py.pith-backup.tmp", "README.md", "extra.py", "main.py", "words.json"]);
        // 技能走的那条一份都不清
        b.put(".SKILL.md.pith-1-2.tmp", "x");
        assert!(write_if(&b.studio, &b.studio.scripts(), "demo", "SKILL.md", "新", true, || Ok(true)).unwrap());
        assert_eq!(b.read(".SKILL.md.pith-1-2.tmp").unwrap(), "x");
    }

    /// 删掉的文件，内置去掉又加回来也不复活
    #[test]
    fn a_deletion_outlives_a_withdrawn_file() {
        let b = Bench::new("seeds-withdrawn");
        b.seed(V2);
        std::fs::remove_file(b.path("extra.py")).unwrap();
        b.seed(V3);
        b.seed(V2);
        assert_eq!(b.names(), ["README.md", "main.py", "words.json"]);
        // 改过的留了下来，后来再删，一样
        b.put("words.json", "我的");
        b.seed(V3);
        std::fs::remove_file(b.path("words.json")).unwrap();
        b.seed(V3);
        b.seed(V2);
        assert_eq!(b.names(), ["README.md", "main.py"]);
    }

    /// 文件换好了、没记成就退出，接着直接启动再新一版：照样跟新版
    #[test]
    fn a_replace_that_was_never_recorded_still_follows() {
        const ONE: &[Script] = &[("demo", &[("main.py", "一")])];
        // 升级、首次种入、首次种入而且一份都没记成：换好 main.py 之后库就写不进。`after` 是第几次改记录时断
        for (before, now, after) in [(Some(V1), V2, 4), (None, V2, 5), (None, ONE, 1)] {
            let b = Bench::new("seeds-unrecorded");
            if let Some(before) = before {
                b.seed(before);
            }
            b.c.execute_batch(&format!(
                "CREATE TEMP TABLE saves (n INTEGER); INSERT INTO saves VALUES (0);
                 CREATE TEMP TRIGGER stop BEFORE UPDATE ON main.settings WHEN NEW.key = '{SCRIPTS_KEY}'
                 BEGIN UPDATE saves SET n = n + 1; SELECT RAISE(FAIL, '断了') WHERE (SELECT n FROM saves) >= {after}; END;"
            )).unwrap();
            assert!(seed(&b.c, &b.studio, now).is_err());
            assert_eq!(b.read("main.py").unwrap(), if now == ONE { "一" } else { "二" });
            b.c.execute_batch("DROP TRIGGER stop; DROP TABLE saves").unwrap();
            b.seed(V3);
            assert_eq!(b.read("main.py").unwrap(), "三", "{after}");
        }
    }

    /// 最后一次核对之后才冒出来的文件：首次种入不盖
    #[test]
    fn a_first_write_never_replaces_an_existing_file() {
        let b = Bench::new("seeds-exclusive");
        let write = || write_if(&b.studio, &b.studio.scripts(), "demo", "main.py", "内置", true, || {
            std::fs::write(b.path("main.py"), "刚存的").unwrap();
            Ok(true)
        });
        assert!(!write().unwrap());
        assert_eq!(b.names(), ["main.py"]);
        assert_eq!(b.read("main.py").unwrap(), "刚存的");
    }

    #[test]
    fn each_studio_is_counted_on_its_own() {
        let mut b = Bench::new("seeds-move");
        let (first, second) = (b.studio.clone(), Studio::new(b.dir.join("Other")));
        second.ensure().unwrap();
        b.seed(V1);
        std::fs::remove_dir_all(b.path("")).unwrap();
        b.studio = second.clone();
        b.seed(V1);
        assert_eq!(b.names(), ["README.md", "main.py", "words.json"]);
        b.put("main.py", "改过");
        // 换回原来的：那边删掉的不复活，两边各算各的
        b.studio = first;
        b.seed(V2);
        assert!(!b.path("").exists());
        b.studio = second.clone();
        b.seed(V2);
        assert_eq!((b.read("main.py").unwrap(), b.read("words.json").unwrap()), ("改过".into(), "[2]".into()));
        // 整个 Studio 挪了地方：没改过的认回来，照样跟新版
        b.studio = Studio::new(b.dir.join("Moved"));
        std::fs::rename(&second.root, &b.studio.root).unwrap();
        // 挪之前删了的，挪完也不补
        std::fs::remove_file(b.path("extra.py")).unwrap();
        b.seed(V2);
        assert_eq!(b.names(), ["README.md", "main.py", "main.py.new", "words.json"]);
        b.seed(V3);
        assert_eq!(b.names(), ["README.md", "main.py", "main.py.new"]);
        assert_eq!((b.read("main.py").unwrap(), b.read("main.py.new").unwrap()), ("改过".into(), "三".into()));
    }

    /// 仓库里的文件都编进来了，没多没少
    #[test]
    fn every_file_in_the_repo_is_seeded() {
        for (folder, files) in SCRIPTS {
            let mut there: Vec<_> = std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("defaults/scripts").join(folder)).unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|n| !n.starts_with('.') && n != "__pycache__")
                .collect();
            there.sort();
            assert_eq!(files.iter().map(|(f, _)| *f).collect::<Vec<_>>(), there, "{folder}");
        }
    }

    /// 启动时种下，从 Studio 里直接跑得通，跑完不留东西
    #[test]
    fn the_seeded_text_audit_runs_from_the_studio() {
        let dir = temp_dir("seeds-run");
        let data = dir.join("data");
        let c = memory_db();
        crate::studio::on_startup(&c, &data);
        crate::studio::seed_resources(&c, &data);
        let studio = crate::studio::resolve(&c, &data);
        let home = studio.scripts().join("text-audit");
        let report = studio.root.join("Reports/demo");
        std::fs::create_dir_all(&report).unwrap();
        std::fs::write(report.join("01-intro.md"), "# 绪论\n\n综上所述，样本太小。\n").unwrap();
        let out = std::process::Command::new("python3").arg(home.join("text_audit.py")).arg("style").arg(&report).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let out: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!((out["findings"][0]["match"].as_str(), out["findings"][0]["line"].as_i64()), (Some("综上所述"), Some(3)));
        assert_eq!(std::fs::read_dir(&home).unwrap().count(), SCRIPTS[0].1.len());
    }
}
