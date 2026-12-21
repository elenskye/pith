//! 大纲、设计说明的独立写入和撤回。
use crate::notes::LogEntry;
use super::{record::{self, Pending}, *};

fn valid(file: &str) -> bool { matches!(file, "大纲.md" | "设计说明.md") }

#[allow(clippy::too_many_arguments)]
pub(crate) fn write(
    data: &Path, studio: &Studio, who: Who<'_>, deck: &str, file: &str, markdown: &str, rev: Option<&str>, cancel: &Cancel,
) -> Result<(String, String, Option<String>), Rejected> {
    if !valid(file) { return Err(Rejected::Invalid); }
    let name = name_arg(deck)?;
    let _guard = DeckGuard::take(studio, name, Some(cancel))?;
    let (name, dir, _) = folder(studio, name, true)?;
    let mut state = DeckState::new(&dir)?;
    let (record, _) = record::load(studio, &dir, &name, None, true)?;
    state.refresh()?;
    let target = dir.join(file);
    let old = read_file(&target)?;
    let path = format!("Decks/{name}/{file}");
    if let Some(bytes) = &old {
        let current = sha(bytes);
        if rev != Some(&current[..12]) {
            return Err(Rejected::Conflict(format!("正文已在，当前 rev 为 {}，先用 pith_decks 看最新的。", &current[..12])));
        }
    }
    let new_rev = sha(markdown.as_bytes())[..12].to_string();
    if old.as_deref() == Some(markdown.as_bytes()) { return Ok((path, new_rev, None)); }
    let mut entry = record::entry(&dir, &name, file, if old.is_some() { "update" } else { "create" }, who)?;
    entry.hashes.insert(path.clone(), Some(crate::kb::index::sig(markdown)));
    let id = entry.id.clone();
    state.check()?;
    if let Some(bytes) = &old {
        atomic(&record::internal(&dir, "text", true)?.join(&id), bytes)?;
    }
    let applied = std::cell::Cell::new(false);
    record::commit(data, studio, &mut state, record.clone(), Pending { entry, before: Box::new(record), publish: None, stage: None, base_sha: None },
        |state| {
            let current = read_file(&target)?;
            if current != old {
                let rev = current.as_ref().map(|bytes| sha(bytes)[..12].to_string());
                return Err(Rejected::Conflict(format!("正文后来又改过，当前 rev 为 {}，先用 pith_decks 看最新的。", rev.as_deref().unwrap_or("无"))));
            }
            state.check()?;
            atomic(&target, markdown.as_bytes())?;
            applied.set(true);
            Ok(())
        }, |dir| {
            let target = dir.join(file);
            if applied.get() && read_file(&target)?.as_deref() == Some(markdown.as_bytes()) {
                match &old {
                    Some(bytes) => atomic(&target, bytes)?,
                    None => fs::remove_file(&target)?,
                }
            }
            Ok(false)
        })?;
    Ok((path, new_rev, Some(id)))
}

pub(super) fn undo(dir: &Path, file: &str, entry: &LogEntry) -> Result<(), Rejected> {
    if !valid(file) { return Err(Rejected::Invalid); }
    let target = dir.join(file);
    let current = read_file(&target)?;
    let original = if entry.action == "update" {
        Some(read_file(&record::internal(dir, "text", false)?.join(&entry.id))?.ok_or(Rejected::Missing)?)
    } else { None };
    if current == original { return Ok(()); }
    let hash = current.as_deref().and_then(|b| std::str::from_utf8(b).ok()).map(crate::kb::index::sig);
    if hash.is_none() || hash != entry.hashes.get(&entry.path).copied().flatten() {
        return Err(Rejected::Conflict("正文后来又改过。".into()));
    }
    match original {
        Some(bytes) => atomic(&target, &bytes)?,
        None => fs::remove_file(&target)?,
    }
    Ok(())
}
