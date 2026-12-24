//! 引擎交回的新文件写进项目（`place`）：3.x 模型改项目里的文件只走这一条路（`word_*`、`excel_*`、`txt_*`、`pdf_*` 交回新文件的字节）。
//!
//! - 只写项目里**能改的**文件夹（主文件夹、挂成能改的）；不写 `.git` 里面；路径先走到真身，软链接指出去的不认。
//! - 一批要么全写、要么一份都不写（`commit`：临时文件 + 改名，中途失败写回原样）。
//! - 改之前拍「之前」的快照（调用方给的 `before_change`，交给它要换掉的那几份；它说盖不住、不让写就一份都不写），
//!   改了都能撤销。换掉快照不拍的文件（被忽略的）时结果里说一句：撤销不回来。

use std::path::{Component, Path, PathBuf};

use super::read::Files;
use crate::engines::Content;

impl Files {
    /// 模型要写的路径 → 真身（文件可以还没有）。必须在能改的文件夹里、不在 `.git` 里
    pub fn resolve_write(&self, raw: &str) -> Result<PathBuf, String> {
        let full = self.writable_area(raw)?;
        let raw = raw.trim();
        if self.folders.iter().any(|(f, _)| *f == full) || full.is_dir() {
            return Err(format!("{raw} 是文件夹，不是文件。"));
        }
        Ok(full)
    }

    /// 能改的一块（文件或文件夹，可以还没有；`.` 是主文件夹）→ 真身
    fn writable_area(&self, raw: &str) -> Result<PathBuf, String> {
        let raw = raw.trim();
        if raw.is_empty() {
            return Err("path 是空的。".into());
        }
        if raw == "." {
            return Ok(self.root.clone());
        }
        let given = if raw == "~" || raw.starts_with("~/") {
            super::home().join(raw.trim_start_matches('~').trim_start_matches('/'))
        } else {
            let p = Path::new(raw);
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                self.root.join(p)
            }
        };
        if given
            .components()
            .any(|c| matches!(c, Component::ParentDir))
        {
            return Err(format!("{raw}：路径里不能有 ..。"));
        }
        // 走到已经在的那一层的真身，后面的照写
        let mut base = given.clone();
        let mut rest: Vec<std::ffi::OsString> = Vec::new();
        let real = loop {
            if let Ok(r) = base.canonicalize() {
                break r;
            }
            match (base.file_name().map(|n| n.to_os_string()), base.parent()) {
                (Some(n), Some(p)) => {
                    rest.push(n);
                    base = p.to_path_buf();
                }
                _ => return Err(format!("{raw} 不在这个项目的文件夹里。")),
            }
        };
        let full = rest.iter().rev().fold(real, |acc, n| acc.join(n));
        if let Some(studio) = &self.studio {
            studio.check_decks_write(&full)?;
            let templates = studio.root.join(crate::decks::templates::FOLDER);
            let preference = studio.skills().join("pith-ppt/偏好.md");
            let preference = crate::project::roots::real(&preference);
            if full.starts_with(crate::project::roots::real(&templates)) || full == preference
                || (full.parent() == preference.parent() && full.file_name().is_some_and(|n| n.eq_ignore_ascii_case("偏好.md"))) {
                return Err("PPT 母版和偏好由 pith_deck_style 管理。".into());
            }
        }
        let Some((folder, writable)) = self
            .folders
            .iter()
            .filter(|(f, _)| full.starts_with(f))
            .max_by_key(|(f, _)| f.as_os_str().len())
        else {
            return Err(format!(
                "{raw} 不在这个项目的文件夹里。项目外的文件不直接改：把改好的内容写在回答里给站主看。"
            ));
        };
        if !writable {
            return Err(format!(
                "{raw} 在只读的文件夹 {} 里，不能改。",
                folder.display()
            ));
        }
        if full
            .strip_prefix(folder)
            .is_ok_and(|r| r.components().any(|c| c.as_os_str().eq_ignore_ascii_case(".git")))
        {
            return Err("不改 .git 里面的东西。".into());
        }
        Ok(full)
    }
}

/// 新建的文件被忽略、不在快照里：撤销这一回时不会删，说一声
fn stays_note(f: &Files, created: &[PathBuf]) -> String {
    let names: Vec<String> = created.iter().filter(|p| f.unsnapped(p)).map(|p| f.rel(p)).collect();
    if names.is_empty() {
        return String::new();
    }
    format!("\n（{} 在被忽略的位置，不在快照里：撤销这一回时不会删掉。）", names.join("、"))
}

/// 换掉了快照不拍的文件：接在结果后面的一句
pub fn unsnapped_note(f: &Files, changed: &[PathBuf]) -> String {
    let names: Vec<String> = changed.iter().filter(|p| f.unsnapped(p)).map(|p| f.rel(p)).collect();
    if names.is_empty() {
        return String::new();
    }
    format!("\n（{} 不在快照里（被忽略的）：这次改动撤销不回来。）", names.join("、"))
}

/// 引擎出的新文件写进项目（`engines::Said::outputs`）：`save_as` 写了就另存到那里（几份时当文件夹）；没写、原文件在项目里能改的
/// 文件夹里、只出一份、后缀一样：换掉原文件；别的存进主文件夹（同名的已经有了加「 (2)」）。项目外的文件从不改。
/// 除了被改的那份原文件，从不盖已有的：`save_as` 撞上别的文件也加「 (2)」
pub fn place(
    f: &Files,
    outputs: &[crate::engines::Output],
    source: Option<&Path>,
    save_as: Option<&str>,
    before_change: &dyn Fn(&[PathBuf]) -> Result<(), String>,
) -> Result<(String, Vec<String>), String> {
    if outputs.is_empty() {
        return Ok((String::new(), Vec::new()));
    }
    let ext = |p: &Path| p.extension().map(|e| e.to_string_lossy().to_lowercase());
    let clean = |name: &str| -> String {
        let n: String = name
            .chars()
            .map(|c| {
                if c == '/' || c == '\\' || c.is_control() {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        let n = n.trim().trim_start_matches('.').to_string();
        if n.is_empty() {
            "引擎交回的文件".into()
        } else {
            n
        }
    };
    // 换原文件也要过写的检查（能改的文件夹、不在 .git 里）：过不了的另存
    let own = source.filter(|s| s.is_file() && f.resolve_write(&s.to_string_lossy()).is_ok_and(|p| p == **s));
    let mut targets: Vec<(PathBuf, bool)> = Vec::new();
    // 不重名：这一批里已经有了（`disk`：或者盘上已经有了）就加「 (2)」
    let unique = |mut p: PathBuf, targets: &[(PathBuf, bool)], disk: bool| -> PathBuf {
        let (stem, dot) = {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            match name.rsplit_once('.') {
                Some((a, b)) if !a.is_empty() => (a.to_string(), format!(".{b}")),
                _ => (name, String::new()),
            }
        };
        let mut n = 2;
        while (disk && p.exists()) || targets.iter().any(|(t, _)| *t == p) {
            p = p.with_file_name(format!("{stem} ({n}){dot}"));
            n += 1;
        }
        p
    };
    for o in outputs {
        let (path, replace) = match save_as {
            Some(raw) if outputs.len() == 1 => {
                let path = f.resolve_write(raw)?;
                let replace = own == Some(path.as_path());
                (unique(path, &targets, !replace), replace)
            }
            Some(raw) => (
                unique(f.resolve_write(&format!("{}/{}", raw.trim_end_matches('/'), clean(&o.filename)))?, &targets, true),
                false,
            ),
            None => match own {
                Some(src) if outputs.len() == 1 && ext(src) == ext(Path::new(&o.filename)) => {
                    (src.to_path_buf(), true)
                }
                _ => (unique(f.resolve_write(&clean(&o.filename))?, &targets, true), false),
            },
        };
        targets.push((path, replace));
    }
    let (mut replaced, mut created) = (Vec::new(), Vec::new());
    for (path, _) in &targets {
        match path.symlink_metadata() {
            Ok(meta) if meta.is_file() => replaced.push(path.clone()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => created.push(path.clone()),
            _ => return Err(format!("{} 不是可写回的文件。", f.rel(path))),
        }
    }
    let note = unsnapped_note(f, &replaced) + &stays_note(f, &created);
    before_change(&replaced)?;
    let files = targets
        .iter()
        .zip(outputs)
        .map(|((p, _), o)| {
            let prior = if replaced.contains(p) {
                Some(std::fs::read(p).map_err(|e| format!("读不了原文件 {}：{e}。一处都没改。", f.rel(p)))?)
            } else {
                match p.symlink_metadata() {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                    _ => return Err(format!("{} 原先没有文件，现在已不能新建。一处都没改。", f.rel(p))),
                }
            };
            Ok((p.clone(), prior, o.content.clone()))
        })
        .collect::<Result<Vec<_>, String>>()?;
    commit(f, files)?;
    let lines: Vec<String> = targets
        .iter()
        .map(|(p, replace)| {
            let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
            format!(
                "- {}（{}{}）",
                f.rel(p),
                human(size),
                if *replace {
                    "，换掉了原文件"
                } else {
                    ""
                }
            )
        })
        .collect();
    let paths = targets.iter().map(|(p, _)| f.rel(p)).collect();
    Ok((format!("交回的文件写进了项目：\n{}{note}", lines.join("\n")), paths))
}

fn human(n: u64) -> String {
    if n >= 1024 * 1024 {
        format!("{:.1} MB", n as f64 / 1048576.0)
    } else {
        format!("{} KB", n.div_ceil(1024))
    }
}

#[cfg(test)]
thread_local! {
    /// 测试用：第几个文件改名时假装失败
    pub(crate) static FAIL_RENAME_AT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// 一起写：先全部写成临时文件，再一个个改名；改名中途失败就把已经换掉的写回原样（原来没有的删掉）
pub fn commit(f: &Files, files: Vec<(PathBuf, Option<Vec<u8>>, Content)>) -> Result<(), String> {
    for (path, _, _) in &files {
        if f.resolve_write(&path.to_string_lossy())? != *path {
            return Err(format!("{} 的位置已变。", f.rel(path)));
        }
    }
    let mut temps: Vec<PathBuf> = Vec::new();
    let cleanup = |temps: &[PathBuf]| {
        for t in temps {
            let _ = std::fs::remove_file(t);
        }
    };
    for (path, _, content) in &files {
        let dir = path.parent().ok_or("路径不对。")?;
        if let Err(e) = std::fs::create_dir_all(dir) {
            cleanup(&temps);
            return Err(format!("建不了文件夹 {}：{e}。一处都没改。", f.rel(dir)));
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let temp = dir.join(format!(
            ".{name}.pith-{}.tmp",
            crate::common::new_uid().unwrap_or_else(|_| "x".into())
        ));
        let written = content.write_to(&temp).and_then(|_| match std::fs::metadata(path) {
            Ok(meta) => std::fs::set_permissions(&temp, meta.permissions()),
            Err(_) => Ok(()),
        });
        if let Err(e) = written {
            let _ = std::fs::remove_file(&temp);
            cleanup(&temps);
            return Err(format!("写不进 {}：{e}。一处都没改。", f.rel(path)));
        }
        temps.push(temp);
    }
    for (i, ((path, prior, _), temp)) in files.iter().zip(&temps).enumerate() {
        #[cfg(test)]
        let forced = FAIL_RENAME_AT.with(|x| x.get()) == Some(i);
        #[cfg(not(test))]
        let forced = false;
        let renamed = if forced {
            Err(std::io::Error::other("测试里假装失败"))
        } else if prior.is_some() {
            std::fs::rename(temp, path)
        } else {
            link_new(temp, path)
        };
        if let Err(e) = renamed {
            let mut stuck: Vec<String> = Vec::new();
            for (done, prior, _) in &files[..i] {
                // 写回也走临时文件加改名：断在半路不留半份
                let restored = match prior {
                    Some(bytes) => {
                        let back = done.with_extension(format!("pith-{}.tmp", crate::common::new_uid().unwrap_or_else(|_| "back".into())));
                        std::fs::write(&back, bytes).and_then(|_| std::fs::rename(&back, done)).inspect_err(|_| {
                            let _ = std::fs::remove_file(&back);
                        })
                    }
                    None => std::fs::remove_file(done),
                };
                if restored.is_err() {
                    stuck.push(f.rel(done));
                }
            }
            cleanup(&temps);
            if !stuck.is_empty() {
                return Err(format!(
                    "换不了 {}：{e}。这几个文件已经改了、没能写回原样，请站主看一下：{}。",
                    f.rel(path),
                    stuck.join("、")
                ));
            }
            return Err(format!(
                "换不了 {}：{e}。已经写回原样，一处都没改。",
                f.rel(path)
            ));
        }
    }
    cleanup(&temps);
    Ok(())
}

/// 改名、不盖已有的。不支持的盘（exFAT、网盘）先看一眼再改
pub(crate) fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let name = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(std::io::Error::other);
    let (source, target) = (name(from)?, name(to)?);
    // 两个路径在调用期间有效。
    if unsafe { libc::renamex_np(source.as_ptr(), target.as_ptr(), libc::RENAME_EXCL) } == 0 {
        return Ok(());
    }
    let e = std::io::Error::last_os_error();
    if !matches!(e.raw_os_error(), Some(libc::ENOTSUP | libc::EINVAL)) {
        return Err(e);
    }
    if to.symlink_metadata().is_ok() {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    std::fs::rename(from, to)
}

/// 新文件落位、不盖已有的：先硬链接（原子的）；盘不支持硬链接（exFAT、网盘）就独占新建再写进去
pub(crate) fn link_new(temp: &Path, path: &Path) -> std::io::Result<()> {
    match std::fs::hard_link(temp, path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(e),
        Err(_) => {
            let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
            let copied = std::fs::File::open(temp).and_then(|mut src| std::io::copy(&mut src, &mut out)).and_then(|_| out.set_permissions(std::fs::metadata(temp)?.permissions())).and_then(|_| out.sync_all());
            if copied.is_err() {
                let _ = std::fs::remove_file(path);
            }
            copied
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn project(
        name: &str,
    ) -> (crate::db::tests::TempDir, crate::db::tests::TempDir, Files) {
        let a = crate::db::tests::temp_dir(&format!("{name}-main"));
        let b = crate::db::tests::temp_dir(&format!("{name}-ro"));
        let files = Files::new(vec![
            (a.canonicalize().unwrap(), true),
            (b.canonicalize().unwrap(), false),
        ]);
        (a, b, files)
    }

    fn out(name: &str, bytes: &[u8]) -> crate::engines::Output {
        crate::engines::Output {
            filename: name.into(),
            mime_type: "application/octet-stream".into(),
            content: bytes.to_vec().into(),
        }
    }

    #[test]
    fn writes_stay_in_writable_folders_and_out_of_git() {
        let (_a, _b, f) = project("w1");
        let ro = f.folders[1].0.clone();
        std::fs::create_dir_all(f.root.join(".git")).unwrap();
        assert!(f.resolve_write("new/dir/a.txt").is_ok());
        assert!(f.resolve_write("../x.txt").unwrap_err().contains(".."));
        assert!(f.resolve_write(".git/config").unwrap_err().contains(".git"));
        assert!(f.resolve_write(".GIT/hooks/pre-commit").unwrap_err().contains(".git"), "大写的也不让写");
        assert!(
            f.resolve_write(&ro.join("a.txt").to_string_lossy())
                .unwrap_err()
                .contains("只读")
        );
        assert!(f.resolve_write("/etc/hosts").unwrap_err().contains("不在"));
        let data = crate::db::tests::temp_dir("w1-data");
        assert!(
            f.resolve_write(&data.join("pith.db").to_string_lossy())
                .unwrap_err()
                .contains("不在"),
            "数据目录写不了"
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&*data, f.root.join("out")).unwrap();
            assert!(
                f.resolve_write("out/x.txt").unwrap_err().contains("不在"),
                "软链接指出去的不认"
            );
        }
    }

    #[test]
    fn sealed_decks_and_templates_cannot_be_project_targets() {
        let dir = crate::db::tests::temp_dir("project-decks");
        let studio = crate::Studio::new(dir.canonicalize().unwrap().join("Studio"));
        studio.ensure().unwrap();
        let main = studio.projects().join("项目");
        std::fs::create_dir(&main).unwrap();
        let templates = studio.root.join(crate::decks::templates::FOLDER);
        std::fs::create_dir_all(&templates).unwrap();
        let mut files = Files::new(vec![(main.clone(), true), (studio.decks(), true), (templates.clone(), true), (studio.skills(), true)]);
        files.studio = Some(studio.clone());
        std::os::unix::fs::symlink(studio.decks(), main.join("link")).unwrap();
        for path in [studio.decks().join("稿.pptx"), main.join("link/稿.pptx"), main.join("../../Decks/稿.pptx"), templates.join("稿.pptx"), studio.skills().join("pith-ppt/偏好.md")] {
            assert!(files.resolve_write(&path.to_string_lossy()).is_err(), "{}", path.display());
        }
    }

    /// 一批要么全写、要么一份都不写：改名中途失败，已经换掉的写回原样、原来没有的删掉
    #[test]
    fn a_batch_is_all_or_nothing() {
        let (_a, _b, f) = project("w3");
        let (a, b) = (f.root.join("a.txt"), f.root.join("b.txt"));
        std::fs::write(&a, "alpha\n").unwrap();
        FAIL_RENAME_AT.with(|x| x.set(Some(1)));
        let err = commit(&f, vec![(a.clone(), Some(b"alpha\n".to_vec()), b"one".to_vec().into()), (b.clone(), None, b"two".to_vec().into())]).unwrap_err();
        FAIL_RENAME_AT.with(|x| x.set(None));
        assert!(err.contains("写回原样"), "{err}");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "alpha\n");
        assert!(!b.exists());
        assert!(std::fs::read_dir(&f.root).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains(".tmp")), "没留临时文件");
        commit(&f, vec![(a.clone(), Some(b"alpha\n".to_vec()), b"one".to_vec().into()), (b.clone(), None, b"two".to_vec().into())]).unwrap();
        assert_eq!((std::fs::read_to_string(&a).unwrap(), std::fs::read_to_string(&b).unwrap()), ("one".into(), "two".into()));
    }

    #[test]
    fn a_new_target_created_while_waiting_for_confirmation_stops_the_batch() {
        let (_a, _b, f) = project("w-new-target");
        let (a, b) = (f.root.join("a.txt"), f.root.join("b.txt"));
        std::fs::write(&a, "原件").unwrap();
        let err = place(&f, &[out("a.txt", b"new"), out("b.txt", b"new")], Some(&a), Some("."), &|replaced| {
            assert!(replaced.is_empty(), "另存到文件夹里撞上原件：加「 (2)」");
            std::fs::write(&b, "站主刚存的文件").unwrap();
            Ok(())
        }).unwrap_err();
        assert!(err.contains("b.txt") && err.contains("原先没有"), "{err}");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "原件");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "站主刚存的文件");
        let err = commit(&f, vec![(a.clone(), Some("原件".as_bytes().to_vec()), b"new".to_vec().into()), (b.clone(), None, b"new".to_vec().into())]).unwrap_err();
        assert!(err.contains("b.txt"));
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "原件");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "站主刚存的文件");
    }

    /// `save_as` 只有写着被改的那份才换掉它；撞上别的文件另起名字。进了忽略位置的新文件说一声撤销不会删
    #[test]
    fn save_as_never_covers_another_file() {
        let (_a, _b, f) = project("w-save-as");
        let (src, other) = (f.root.join("a.docx"), f.root.join("别的.docx"));
        std::fs::write(&src, "old").unwrap();
        std::fs::write(&other, "别的").unwrap();
        let ok = |_: &[PathBuf]| Ok(());
        let (text, paths) = place(&f, &[out("a.docx", b"new")], Some(&src), Some("别的.docx"), &ok).unwrap();
        assert!(paths == ["别的 (2).docx"] && !text.contains("换掉了原文件"), "{text}");
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "别的");
        let (text, paths) = place(&f, &[out("a.docx", b"new")], Some(&src), Some("a.docx"), &ok).unwrap();
        let target = |raw| crate::chat::opened::target(&f, Some(&src), Some(raw));
        assert!(target("别的.docx").is_none() && target("a.docx").is_some(), "Word 开着的检查只看会被换掉的那份");
        assert!(paths == ["a.docx"] && text.contains("换掉了原文件") && std::fs::read(&src).unwrap() == b"new", "{text}");
    }

    #[test]
    fn engine_outputs_replace_the_original_or_land_in_the_main_folder() {
        let (_a, _b, f) = project("w5");
        std::fs::write(f.root.join("a.docx"), "old").unwrap();
        let src = f.root.join("a.docx");
        let snapped = std::cell::Cell::new(0);
        let (text, paths) = place(&f, &[out("a.docx", b"new")], Some(&src), None, &|_| {
            snapped.set(snapped.get() + 1);
            Ok(())
        }).unwrap();
        assert!(text.contains("换掉了原文件") && std::fs::read(&src).unwrap() == b"new");
        assert_eq!(snapped.get(), 1, "写之前拍了快照");
        assert_eq!(paths, ["a.docx"]);
        place(
            &f,
            &[out("a.docx", b"v2")],
            Some(&src),
            Some("out/b.docx"),
            &|_| Ok(()),
        )
        .unwrap();
        assert_eq!(std::fs::read(f.root.join("out/b.docx")).unwrap(), b"v2");
        // 项目外的原文件（文献库、知识库）不改：存进主文件夹，同名的加 (2)
        let lib = crate::db::tests::temp_dir("w5-lib");
        let outside = lib.join("a.docx");
        std::fs::write(&outside, "lib").unwrap();
        let (text, paths) = place(&f, &[out("a.docx", b"x")], Some(&outside), None, &|_| Ok(())).unwrap();
        assert!(text.contains("a (2).docx"), "{text}");
        assert_eq!(paths, ["a (2).docx"]);
        assert_eq!(std::fs::read(&outside).unwrap(), b"lib");
        assert!(
            place(
                &f,
                &[out("x.pdf", b"x")],
                None,
                Some(&f.folders[1].0.join("x.pdf").to_string_lossy()),
                &|_| Ok(())
            )
            .unwrap_err()
            .contains("只读")
        );
        // 原文件在 .git 里：不换它，另存进主文件夹
        std::fs::create_dir_all(f.root.join(".git")).unwrap();
        let inside_git = f.root.join(".git/c.docx");
        std::fs::write(&inside_git, "git").unwrap();
        place(&f, &[out("c.docx", b"x")], Some(&inside_git), None, &|_| Ok(())).unwrap();
        assert_eq!((std::fs::read(&inside_git).unwrap(), std::fs::read(f.root.join("c.docx")).unwrap()), (b"git".to_vec(), b"x".to_vec()));
    }

    #[test]
    fn unsnapped_files_and_same_names() {
        let (_a, _b, f) = project("w6");
        let none = |_: &[PathBuf]| -> Result<(), String> { Ok(()) };
        // 换掉被忽略的文件，结果里说撤销不回来；新建的、拍得到的不说
        std::fs::write(f.root.join(".gitignore"), "out/\n").unwrap();
        std::fs::create_dir_all(f.root.join("out")).unwrap();
        std::fs::write(f.root.join("out/r.docx"), "old").unwrap();
        let (said, _) = place(&f, &[out("r.docx", b"new")], Some(&f.root.join("out/r.docx")), None, &none).unwrap();
        assert!(said.contains("不在快照里"), "{said}");
        let (said, _) = place(&f, &[out("plain.docx", b"x")], None, None, &none).unwrap();
        assert!(!said.contains("不在快照里"), "{said}");
        // 一次交回几份同名的不互相盖掉
        place(&f, &[out("p.pdf", b"1"), out("p.pdf", b"2")], None, Some("parts"), &none).unwrap();
        assert_eq!(std::fs::read(f.root.join("parts/p.pdf")).unwrap(), b"1");
        assert_eq!(std::fs::read(f.root.join("parts/p (2).pdf")).unwrap(), b"2");
    }

    /// 快照盖不住要换掉的那份（调用方说不让写）：一份都不写；交给它的只有要换掉的、原来就在的
    #[test]
    fn nothing_is_written_when_the_snapshot_cannot_cover_it() {
        let (_a, _b, f) = project("w7");
        let src = f.root.join("a.txt");
        std::fs::write(&src, "old").unwrap();
        let seen = std::cell::RefCell::new(Vec::new());
        let refuse = |r: &[PathBuf]| -> Result<(), String> {
            seen.borrow_mut().extend(r.iter().cloned());
            Err("撤不回，没写。".into())
        };
        let err = place(&f, &[out("a.txt", b"new"), out("b.txt", b"x")], Some(&src), Some("out"), &refuse).unwrap_err();
        assert_eq!(err, "撤不回，没写。");
        assert!(seen.borrow().is_empty(), "另存的新文件不算换掉");
        let err = place(&f, &[out("a.txt", b"new")], Some(&src), None, &refuse).unwrap_err();
        assert!(err.contains("撤不回"));
        assert_eq!(*seen.borrow(), std::slice::from_ref(&src));
        assert_eq!(std::fs::read(&src).unwrap(), b"old");
        assert!(!f.root.join("out").exists());
    }
}
