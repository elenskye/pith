use std::path::{Path, PathBuf};
use crate::Studio;

pub(crate) const FOLDER: &str = "Skills/pith-ppt/templates";
const BUILTIN: &str = "Pith 默认.pptx";

pub(crate) fn ensure(studio: &Studio) -> Result<(), String> {
    let _guard = crate::notes::WriteGuard::take(studio)?;
    let mut dir = studio.root.clone();
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err("Studio 请用实际文件夹。".into());
    }
    for part in FOLDER.split('/') {
        dir.push(part);
        match std::fs::create_dir(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && dir.symlink_metadata().is_ok_and(|m| m.is_dir()) => {}
            Err(e) => return Err(crate::common::err(e)),
        }
    }
    crate::studio::ensure_readonly(studio, &format!("{FOLDER}/{BUILTIN}"), engine_ppt::template::builtin()).map_err(crate::common::err)
}

pub(crate) fn resolve(studio: &Studio, raw: &str) -> Result<PathBuf, String> {
    let name = raw.strip_prefix(FOLDER).and_then(|s| s.strip_prefix('/')).ok_or("模板路径不对。")?;
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\'])
        || !Path::new(name).extension().is_some_and(|e| e.eq_ignore_ascii_case("pptx") || e.eq_ignore_ascii_case("potx"))
    {
        return Err("模板路径不对。".into());
    }
    if !studio.root.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err("Studio 请用实际文件夹。".into());
    }
    crate::studio_index::current(studio, raw).map_err(crate::common::err)?
        .filter(|(_, m)| m.is_file()).map(|(path, _)| path).ok_or("找不到模板。".into())
}
