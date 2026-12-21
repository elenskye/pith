//! 题录里的本机附件：文件导入和入库队列共用。

use super::formats::links;
use crate::originals::{Placed, Staged};
use crate::studio::Studio;
use rusqlite::Connection;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

pub(super) fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// 题录里写着的附件：查、复制、挂上。没成的整批撤销时，放好的文件也撤掉
pub(super) struct Attach<'a> {
    pub(super) home: &'a Path,
    pub(super) data: &'a Path,
    /// 题录文件所在的文件夹（解相对路径）
    pub(super) base: Option<PathBuf>,
    pub(super) studio: Studio,
    pub(super) placed: Vec<Placed>,
}

/// 准备好挂上的附件：（临时文件，扩展名，文件名）
pub(super) type Ready = (Staged, String, String);

impl Attach<'_> {
    fn resolve(&self, p: &str) -> Option<PathBuf> {
        let path = Path::new(p);
        if path.is_absolute() {
            return Some(path.to_path_buf());
        }
        if links::windows_absolute(p) {
            return None;
        }
        match p.strip_prefix("~/") {
            Some(rest) => Some(self.home.join(rest)),
            None => self.base.as_ref().map(|base| base.join(path)),
        }
    }

    pub(super) fn undo(&mut self) {
        for p in self.placed.drain(..) {
            p.undo(&self.studio);
        }
    }

    /// 一个文件能不能收：不收的地方先挡（不碰文件），再看在不在、是不是收的类型，最后复制进临时文件
    fn ready(&self, c: &Connection, path: &Path) -> Result<Ready, String> {
        if let Some(why) = super::intake::forbidden(path, self.home, self.data, &self.studio) {
            return Err(why);
        }
        if !path.is_file() {
            return Err("找不到这个文件。".into());
        }
        let name = file_name(path);
        if crate::edit::content_type_of(&crate::paths::extension_lowercase(Path::new(&name))).is_none() {
            return Err("不收这种文件。".into());
        }
        let (staged, ext) = crate::edit::attachment_stage(c, &self.studio, path, &name)?;
        Ok((staged, ext, name))
    }

    /// 记录里写着的本机附件：能收的复制好，收进来的那几段从字段里拿掉（没收的原样留着）。交回准备好的和没收的（文件名，为什么）
    pub(super) fn stage(&self, c: &Connection, fields: &mut BTreeMap<String, String>) -> (Vec<Ready>, Vec<(String, String)>) {
        let (mut ready, mut skipped) = (Vec::new(), Vec::new());
        let Some((key, all)) = links::file_links(fields) else { return (ready, skipped) };
        let mut kept = Vec::new();
        let mut seen = HashSet::new();
        for l in &all {
            let Some(p) = &l.path else {
                kept.push(l);
                continue;
            };
            match self.resolve(p).ok_or_else(|| "找不到这个文件。".to_string()).and_then(|path| self.ready(c, &path)) {
                // 同一条里写了两遍的同一份只挂一次
                Ok(x) if !seen.insert(x.0.sha256.clone()) => {}
                Ok(x) => ready.push(x),
                Err(why) => {
                    kept.push(l);
                    skipped.push((p.rsplit(['/', '\\']).next().unwrap_or(p).to_string(), why));
                }
            }
        }
        match links::rest_value(key, &kept) {
            Some(v) => fields.insert(key.to_string(), v),
            None => fields.remove(key),
        };
        (ready, skipped)
    }
}
