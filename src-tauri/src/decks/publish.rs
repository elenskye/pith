//! 交稿只新增版本，撤稿先挪走再核对。
use std::os::unix::fs::MetadataExt;

use crate::notes::LogEntry;
use super::{record::{self, Pending, Record, Version}, *};

#[derive(Debug, serde::Serialize)]
pub(crate) struct Published {
    pub(crate) reference: String,
    pub(crate) version: u64,
    pub(crate) entry: String,
}

pub(crate) fn run(data: &Path, studio: &Studio, who: Who<'_>, reference: &str, cancel: &Cancel) -> Result<Published, Rejected> {
    let (name, file) = split_ref(reference)?;
    let rev = draft_number(file).ok_or(Rejected::Invalid)?;
    let _guard = DeckGuard::take(studio, name, Some(cancel))?;
    let (name, dir, _) = folder(studio, name, false)?;
    let mut state = DeckState::new(&dir)?;
    let (mut record, _) = record::load(studio, &dir, &name, None, true)?;
    state.refresh()?;
    record::check_draft_name(&state, &name, &mut record, rev)?;
    let draft = record.draft.as_ref().filter(|d| d.current.revision == rev)
        .ok_or_else(|| stale(&name, record.draft.as_ref()))?;
    let bytes = checked(&record::draft_path(&dir, rev), &draft.current.sha)?;
    commit(data, studio, who, &mut state, &name, record, &bytes, cancel)
}

pub(crate) fn import(data: &Path, studio: &Studio, who: Who<'_>, deck: &str, bytes: &[u8], cancel: &Cancel) -> Result<Published, Rejected> {
    let name = name_arg(deck)?;
    let _guard = DeckGuard::take(studio, name, Some(cancel))?;
    let (name, dir, created) = folder(studio, name, true)?;
    let mut state = DeckState::new(&dir)?;
    let result = (|| {
        let (record, _) = record::load(studio, &dir, &name, None, true)?;
        state.refresh()?;
        if !versions(&dir, &name)?.is_empty() || !record.versions.is_empty() || record.draft.is_some() {
            return Err(Rejected::Refused("已有的稿在草稿上改，或换个名字。".into()));
        }
        // 先存空记录，孤儿留底只占版号。
        state.save(&record)?;
        commit(data, studio, who, &mut state, &name, record, bytes, cancel)
    })();
    if result.is_err() && created && state.matches(&dir) && fs::read_dir(&dir)?.all(|e| e.is_ok_and(|e| e.file_name() == ".pith")) {
        let _ = fs::remove_dir_all(dir.join(".pith"));
        let _ = fs::remove_dir(&dir);
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn commit(data: &Path, studio: &Studio, who: Who<'_>, state: &mut DeckState, name: &str, record: Record, bytes: &[u8], cancel: &Cancel) -> Result<Published, Rejected> {
    let dir = state.dir.clone();
    let dir = dir.as_path();
    let version = record::next_version(dir, name, &record)?;
    let file = format!("{name}-v{version}.pptx");
    let mut v = Version::from_bytes(version, &file, bytes, cancel)?;
    let entry = record::entry(dir, name, &file, "publish", who)?;
    v.entry = Some(entry.id.clone());
    v.published_sha = Some(v.pristine_sha.clone());
    v.published_at = crate::text::now_iso();
    let base = record.draft.as_ref().and_then(|d| d.current.base.as_ref());
    let rev = record.draft.as_ref().map_or(0, |d| d.current.revision);
    if let Some(draft) = &record.draft {
        v.template = draft.current.template.clone();
        v.base = base.map(|b| b.version);
        v.revision = Some(rev);
        v.draft = Some(draft.clone());
    }
    let observed = gate::check(dir, name, &record, base, rev, (None, None), cancel)?;
    let id = entry.id.clone();
    #[cfg(test)]
    super::tests::hook("before_files")?;
    state.check()?;
    let pristine = record::internal(dir, "pristine", true)?.join(&file);
    let pith = dir.join(".pith");
    let stage = stage(&pith, bytes, "tmp", 0o644)?;
    let target = dir.join(&file);
    let backup = match state.check().and_then(|()| super::stage(pristine.parent().unwrap(), bytes, "tmp", 0o644)) {
        Ok(path) => path,
        Err(e) => { state.remove_staged(&stage); return Err(e); }
    };
    let linked = state.check().and_then(|()| fs::hard_link(&backup, &pristine).map_err(|e| Rejected::Failed(format!("存不了留底：{e}"))));
    state.remove_staged(&backup);
    if let Err(e) = linked {
        state.remove_staged(&stage);
        return Err(e);
    }
    #[cfg(test)]
    super::tests::hook("after_pristine")?;
    let mut next = record.clone();
    next.upsert(v);
    for v in next.versions.iter_mut().rev().filter(|v| v.draft.is_some()).skip(5) { v.draft = None; }
    next.draft = None;
    let pending = Pending { entry, before: Box::new(record.clone()), publish: Some(version),
        stage: Some(stage.file_name().unwrap().to_string_lossy().into_owned()), base_sha: observed.clone() };
    let linked = std::cell::Cell::new(false);
    let result = record::commit(data, studio, state, next, pending, |state| {
        if cancel.is_cancelled() { return Err(Rejected::Failed("已取消。".into())); }
        #[cfg(test)]
        super::tests::hook("before_link")?;
        state.check()?;
        gate::check(dir, name, &record, base, rev, (observed.as_deref(), None), cancel)?;
        state.check()?;
        fs::hard_link(&stage, &target).map_err(|e| Rejected::Failed(format!("交不了稿（需要文件系统支持硬链接，且同名文件不能已存在）：{e}")))?;
        linked.set(true);
        #[cfg(test)]
        super::tests::hook("after_link")?;
        state.check()?;
        gate::check(dir, name, &record, base, rev, (observed.as_deref(), Some(version)), cancel)?;
        Ok(())
    }, |current| {
        if !linked.get() { return Ok(false); }
        reclaim(&current.join(&file), &current.join(".pith"), &id,
            Some(&current.join(stage.strip_prefix(dir).unwrap())), &sha(bytes))
    });
    result?;
    Ok(Published { reference: canonical_ref(name, Kind::Version(version)), version, entry: id })
}

// 挪走再核对，站主保存过的成品放回原名。
pub(super) fn reclaim(target: &Path, pith: &Path, id: &str, stage: Option<&Path>, expected: &str) -> Result<bool, Rejected> {
    let meta = match target.symlink_metadata() {
        Ok(m) if m.is_file() => m,
        Ok(_) => return Err(Rejected::Invalid),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    let out_dir = pith.join(format!("out-{id}"));
    real_dir(&out_dir, true)?;
    let out = out_dir.join(target.file_name().ok_or(Rejected::Invalid)?);
    if out.symlink_metadata().is_ok() { return Err(Rejected::Conflict("收回时已有同名文件。".into())); }
    fs::rename(target, &out)?;
    let moved = out.symlink_metadata()?;
    let same_inode = |a: &fs::Metadata, b: &fs::Metadata| a.ino() == b.ino() && a.dev() == b.dev();
    let same = same_inode(&meta, &moved)
        && stage.is_none_or(|p| p.symlink_metadata().is_ok_and(|m| same_inode(&m, &moved)))
        && read_file(&out)?.is_some_and(|b| sha(&b) == expected);
    if same {
        fs::remove_file(&out)?;
    } else {
        fs::hard_link(&out, target)?;
        fs::remove_file(&out)?;
    }
    let _ = fs::remove_dir(out_dir);
    Ok(!same)
}

pub(super) fn undo(data: &Path, dir: &Path, name: &str, record: &mut Record, entry: &LogEntry) -> Result<(), Rejected> {
    let file = entry.path.rsplit('/').next().ok_or(Rejected::Invalid)?;
    let version = version_number(name, file).ok_or(Rejected::Invalid)?;
    let out_dir = dir.join(".pith").join(format!("out-{}", entry.id));
    let found = version_file(dir, name, Some(version))?;
    let Some(v) = record.get(version).cloned() else {
        if found.is_some() || record.retired < version { return Err(Rejected::Conflict("这一版已经不是当时交的那份。".into())); }
        // 上次撤到一半：记录已经去掉，只差把这条日志挪出来的成品收进回收站
        if real_dir(&out_dir, false)? {
            for left in fs::read_dir(&out_dir)? { crate::originals::Trash::for_data(data).put(&left?.path()).map_err(Rejected::Failed)?; }
            let _ = fs::remove_dir(out_dir);
        }
        return Ok(());
    };
    let target = dir.join(found.ok_or(Rejected::Missing)?.1);
    if v.entry.as_deref() != Some(entry.id.as_str()) {
        return Err(Rejected::Conflict("这一版已经不是当时交的那份。".into()));
    }
    if crate::chat::opened::open_in_office(&target) { return Err(Rejected::Locked(version)); }
    if record.draft.as_ref().is_some_and(|d| d.current.base.as_ref().is_some_and(|b| b.version == version)) {
        return Err(Rejected::Conflict("先撤草稿。".into()));
    }
    let file = v.file.as_str();
    let out = out_dir.join(file);
    let expected = match &v.published_sha {
        Some(hash) => hash,
        None if !v.adopted && v.pristine_from.is_none()
            && read_file(&record::internal(dir, "pristine", false)?.join(&v.file))?
                .is_some_and(|b| sha(&b) == v.pristine_sha) => &v.pristine_sha,
        None => return Err(Rejected::Conflict(format!("v{version} 的原样找不到了，撤不了，文件没动。"))),
    };
    let latest = versions(dir, name)?.last().is_none_or(|(v, _)| *v <= version);
    if !target.symlink_metadata()?.is_file() { return Err(Rejected::Invalid); }
    real_dir(&out_dir, true)?;
    if out.symlink_metadata().is_ok() { return Err(Rejected::Conflict("撤稿时已有同名文件。".into())); }
    fs::rename(&target, &out)?;
    #[cfg(test)]
    super::tests::hook("after_move")?;
    if sha(&read_file(&out)?.ok_or(Rejected::Missing)?) != *expected {
        if target.symlink_metadata().is_ok() { return Err(Rejected::Conflict(format!("v{version} 后来又改过，原文件已保留。"))); }
        fs::hard_link(&out, &target)?;
        fs::remove_file(&out)?;
        return Err(Rejected::Conflict(format!("v{version} 后来又改过。")));
    }
    record.versions.retain(|v| v.version != version);
    record.retired = record.retired.max(version);
    if latest && record.draft.is_none() { record.draft = v.draft; }
    record::save(dir, record)?;
    #[cfg(test)]
    super::tests::hook("after_undo_save")?;
    if out.symlink_metadata().is_ok_and(|m| m.is_file()) { crate::originals::Trash::for_data(data).put(&out).map_err(Rejected::Failed)?; }
    let _ = fs::remove_dir(out_dir);
    if !record.versions.iter().any(|v| v.pristine_from.as_deref() == Some(file)) {
        let pristine = record::internal(dir, "pristine", false)?.join(file);
        if pristine.is_file() { fs::remove_file(pristine)?; }
    }
    Ok(())
}
