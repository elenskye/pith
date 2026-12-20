//! 大纲、设计说明的独立写入和撤回。
use crate::notes::LogEntry;
use super::{record::{self, Pending}, *};

fn valid(file: &str) -> bool { matches!(file, "大纲.md" | "设计说明.md") }

pub(crate) fn write(
    _data: &Path, studio: &Studio, who: Who<'_>, deck: &str, file: &str, markdown: &str, cancel: &Cancel,
) -> Result<(String, Option<String>), Rejected> {
    if !valid(file) { return Err(Rejected::Invalid); }
    let name = name_arg(deck)?;
    let _guard = DeckGuard::take(studio, name, Some(cancel))?;
    let (name, dir) = folder(studio, name, true)?;
    let (record, _) = record::load(studio, &dir, &name, None)?;
    let target = dir.join(file);
    let old = read_file(&target)?;
    let path = format!("Decks/{name}/{file}");
    if old.as_deref() == Some(markdown.as_bytes()) { return Ok((path, None)); }
    let mut entry = record::entry(&dir, &name, file, if old.is_some() { "update" } else { "create" }, who)?;
    entry.hashes.insert(path.clone(), Some(crate::kb::index::sig(markdown)));
    let id = entry.id.clone();
    if let Some(bytes) = &old {
        atomic(&record::internal(&dir, "text", true)?.join(&id), bytes)?;
    }
    let applied = std::cell::Cell::new(false);
    record::commit(studio, &dir, record.clone(), Pending { entry, before: Box::new(record), publish: None, stage: None, base_sha: None },
        || {
            if read_file(&target)? != old { return Err(Rejected::Conflict("正文后来又改过。".into())); }
            atomic(&target, markdown.as_bytes())?;
            applied.set(true);
            Ok(())
        }, || {
            if applied.get() && read_file(&target)?.as_deref() == Some(markdown.as_bytes()) {
                match &old {
                    Some(bytes) => atomic(&target, bytes)?,
                    None => fs::remove_file(&target)?,
                }
            }
            Ok(false)
        })?;
    Ok((path, Some(id)))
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
