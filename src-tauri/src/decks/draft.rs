//! 草稿修订。
use super::{record::{self, Base, Draft, Pending, Step}, *};

pub(crate) enum Target<'a> {
    Create { deck: &'a str, template: &'a str },
    Edit { file: &'a str },
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct Drafted {
    pub(crate) reference: String,
    pub(crate) revision: u64,
    pub(crate) base: Option<u64>,
    pub(crate) entry: String,
    pub(crate) new_entry: bool,
    pub(crate) notices: Vec<String>,
}

/// 没起成草稿时不留空文件夹；有东西的文件夹删不掉，不受影响。
struct Empty {
    dir: PathBuf,
    identity: fs::Metadata,
    paths: Vec<PathBuf>,
}

impl Drop for Empty {
    fn drop(&mut self) {
        if !self.dir.symlink_metadata().is_ok_and(|m| m.is_dir() && m.dev() == self.identity.dev() && m.ino() == self.identity.ino()) {
            return;
        }
        for path in self.paths.iter().rev() {
            let _ = fs::remove_dir(path);
        }
    }
}

pub(crate) fn write(
    data: &Path, studio: &Studio, who: Who<'_>, target: Target<'_>, cancel: &Cancel, preview: bool,
    engine: impl FnOnce(Option<&Path>) -> Result<Vec<u8>, String>,
) -> Result<Drafted, Rejected> {
    let (raw, create, template) = match target {
        Target::Create { deck, template } => (deck, true, template),
        Target::Edit { file } => (file, false, ""),
    };
    let resolved;
    let raw = if !create && !raw.starts_with("Decks/") {
        resolved = locate(studio, raw, true).ok_or(Rejected::Invalid)??;
        resolved.reference.as_str()
    } else { raw };
    let (name, file) = if raw.strip_prefix("Decks/").is_some_and(|s| s.contains('/')) {
        let (name, file) = split_ref(raw)?;
        (name, Some(file))
    } else if create { (name_arg(raw)?, None) } else { return Err(Rejected::Invalid); };
    let _guard = DeckGuard::take(studio, name, Some(cancel))?;
    let (name, dir, created) = folder(studio, name, create && file.is_none())?;
    let mut state = DeckState::new(&dir)?;
    let mut empty = Empty { dir: dir.clone(), identity: state.directory.metadata()?, paths: if created { vec![dir.clone()] } else { Vec::new() } };
    let (mut record, mut notices) = record::load(studio, &dir, &name, None, !preview)?;
    state.refresh()?;
    if !preview && let Some(r) = file.and_then(draft_number) {
        record::check_draft_name(&state, &name, &mut record, r)?;
    }
    let files = versions(&dir, &name)?;
    let revision = record::next_revision(&dir, &record)?;
    let current = record.draft.clone();
    let current_revision = current.as_ref().map_or(0, |d| d.current.revision);
    let mut base = current.as_ref().and_then(|d| d.current.base.clone());
    let mut base_bytes = None;
    let mut template = template.to_string();
    let mut input = None;
    if create {
        if let Some((v, f)) = files.last() {
            return Err(Rejected::Refused(format!("照 v{v} 改（`ppt_edit`，file=Decks/{name}/{f}）；要从头来就另起一份新稿。")));
        }
        if let Some(v) = record.versions.last() { return Err(gate::missing(v.version)); }
        if let Some(file) = file {
            let r = draft_number(file).ok_or(Rejected::Invalid)?;
            if current.as_ref().is_none_or(|d| d.current.revision != r) { return Err(stale(&name, current.as_ref())); }
            if base.is_some() { return Err(Rejected::Invalid); }
        } else if current.is_some() {
            return Err(stale(&name, current.as_ref()));
        }
    } else {
        let file = file.ok_or(Rejected::Invalid)?;
        if let Some(r) = draft_number(file) {
            let d = current.as_ref().filter(|d| d.current.revision == r).ok_or_else(|| stale(&name, current.as_ref()))?;
            input = Some(checked(&record::draft_path(&dir, r), &d.current.sha)?);
            template = d.current.template.clone();
        } else {
            let v = version_number(&name, file).ok_or(Rejected::Invalid)?;
            if let Some(d) = &current {
                if let Some((latest, _)) = files.last() && *latest != v {
                    return Err(gate::newer(*latest, d.current.revision));
                }
                let bottom = d.current.base.as_ref().map_or("无底稿".into(), |b| format!("底稿 v{}", b.version));
                return Err(Rejected::Refused(format!("有没交的草稿 r{}（{bottom}）。接着改用它；要丢掉它从 v{v} 重来，先 `pith_deck_publish` 写 `action: discard`。", d.current.revision)));
            }
            let original = gate::base(&mut state, &name, &mut record, v, cancel, !preview)?;
            notices.extend(original.notices);
            template = record.get(v).unwrap().template.clone();
            base = Some(Base { version: v, sha: original.sha, copy: format!("base-r{revision}.pptx") });
            base_bytes = Some(original.bytes.clone());
            input = Some(original.bytes);
        }
    }
    let observed = if base_bytes.is_some() {
        base.as_ref().map(|b| b.sha.clone())
    } else {
        gate::check(&dir, &name, &record, base.as_ref(), current_revision, (None, None), cancel)?
    };
    #[cfg(test)]
    super::tests::hook("after_gate")?;
    state.check()?;
    for path in [dir.join(".pith"), dir.join(".pith/draft")] {
        if !real_dir(&path, false)? {
            fs::create_dir(&path)?;
            empty.paths.push(path);
        }
    }
    let draft_dir = record::internal(&dir, "draft", false)?;
    let temp = input.as_deref().map(|b| stage(&draft_dir, b, "pptx", 0o600)).transpose()?;
    let result = engine(temp.as_deref());
    #[cfg(test)]
    let hook = super::tests::hook("after_engine");
    if let Some(p) = temp { state.remove_staged(&p); }
    #[cfg(test)]
    hook?;
    state.check()?;
    let bytes = result.map_err(Rejected::Failed)?;
    if cancel.is_cancelled() { return Err(Rejected::Failed("已取消。".into())); }
    if preview || bytes.is_empty() { return Err(Rejected::NoOutput); }
    gate::document(&bytes, cancel)?;
    let mut entry = record::entry(&dir, &name, &format!("草稿-r{revision}.pptx"), "draft", who)?;
    let merge = current.as_ref().is_some_and(|d| who.merge.contains(&d.current.entry));
    if merge { entry.id = current.as_ref().unwrap().current.entry.clone(); }
    let mut undo = current.as_ref().map_or_else(Vec::new, |d| d.undo.clone());
    if !merge && let Some(d) = current { undo.push(d.current); }
    let step = Step { revision, sha: sha(&bytes), template, base: base.clone(), entry: entry.id.clone(), issued_name: Some(name.clone()) };
    let mut next = record.clone();
    next.revisions = revision;
    next.draft = Some(Draft { current: step, undo });
    let new_path = record::draft_path(&dir, revision);
    #[cfg(test)]
    super::tests::hook("before_files")?;
    gate::check(&dir, &name, &record, base.as_ref(), current_revision, (observed.as_deref(), None), cancel)?;
    state.check()?;
    atomic(&new_path, &bytes)?;
    if let Some(b) = base_bytes {
        if let Err(e) = state.check() {
            if let Some(current) = state.current_dir() && state.check_at(&current).is_ok() {
                let _ = fs::remove_file(record::draft_path(&current, revision));
            }
            return Err(e);
        }
        if let Err(e) = atomic(&draft_dir.join(&base.as_ref().unwrap().copy), &b) {
            record.revisions = revision;
            state.save(&record)?;
            let _ = fs::remove_file(new_path);
            return Err(e);
        }
    }
    let id = entry.id.clone();
    record::commit(data, studio, &mut state, next, Pending { entry, before: Box::new(record), publish: None, stage: None, base_sha: None },
        |_| Ok(()), |_| Ok(false))?;
    Ok(Drafted { reference: canonical_ref(&name, Kind::Draft(revision)), revision,
        base: base.map(|b| b.version), entry: id, new_entry: !merge, notices })
}

pub(crate) fn discard(data: &Path, studio: &Studio, who: Who<'_>, reference: &str, cancel: &Cancel) -> Result<String, Rejected> {
    let (name, file) = split_ref(reference)?;
    let r = draft_number(file).ok_or(Rejected::Invalid)?;
    let _guard = DeckGuard::take(studio, name, Some(cancel))?;
    let (name, dir, _) = folder(studio, name, false)?;
    let mut state = DeckState::new(&dir)?;
    let (mut record, _) = record::load(studio, &dir, &name, None, true)?;
    state.refresh()?;
    record::check_draft_name(&state, &name, &mut record, r)?;
    let d = record.draft.as_ref().filter(|d| d.current.revision == r).ok_or_else(|| stale(&name, record.draft.as_ref()))?;
    let entry = record::entry(&dir, &name, &format!("草稿-r{r}.pptx"), "discard", who)?;
    let mut next = record.clone();
    next.discarded.push((entry.id.clone(), d.clone()));
    if next.discarded.len() > 5 { next.discarded.remove(0); }
    next.draft = None;
    let id = entry.id.clone();
    record::commit(data, studio, &mut state, next, Pending { entry, before: Box::new(record), publish: None, stage: None, base_sha: None },
        |_| Ok(()), |_| Ok(false))?;
    Ok(id)
}
