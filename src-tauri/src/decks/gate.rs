//! 起草与交稿的闸门，只比文件字节和引擎的内容比较。
use engine_ppt::{Document, Open, readback};

use super::{record::{self, Base, Record, Version}, *};

/// 引擎现在的指纹前缀；存着的旧前缀拿留底重算，不换字符串
const PREFIX: &str = "ppt2:";

pub(super) fn document(bytes: &[u8], cancel: &Cancel) -> Result<Document, Rejected> {
    let doc = Document::open(bytes, &Open { cancel: Some(cancel.clone()), ..Default::default() })
        .map_err(|e| Rejected::Refused(format!("{e}。在 PowerPoint 里修好存一遍，或另起一份新稿。")))?;
    if doc.format() != engine_ppt::Format::Pptx { return Err(Rejected::Refused("请在 PowerPoint 里另存成 .pptx。".into())); }
    Ok(doc)
}

pub(super) fn fingerprint(bytes: &[u8], cancel: &Cancel) -> Result<String, Rejected> {
    readback::fingerprint(&document(bytes, cancel)?, cancel)
        .map_err(|e| Rejected::Refused(format!("{e}。在 PowerPoint 里修好存一遍，或另起一份新稿。")))
}

fn same(a: &[u8], b: &[u8], cancel: &Cancel) -> bool {
    document(a, cancel).and_then(|a| document(b, cancel).map(|b| (a, b)))
        .is_ok_and(|(a, b)| readback::same_content(&a, &b, cancel).unwrap_or(false))
}

pub(super) struct Input {
    pub bytes: Vec<u8>,
    pub sha: String,
    pub notices: Vec<String>,
}

fn lower_pristine(dir: &Path, pristine: &Path, name: &str, record: &Record, version: u64) -> Result<Option<String>, Rejected> {
    let files = versions(dir, name)?;
    Ok(versions(pristine, name)?.into_iter().rev()
        .find(|(v, _)| *v < version && (record.get(*v).is_some() || files.iter().any(|(n, _)| n == v)))
        .map(|(_, f)| f))
}

/// 先找自己的留底，再找固定借用或最近的低版留底。
pub(super) fn original(
    dir: &Path, name: &str, record: &mut Record, product: (u64, &str),
    bytes: &[u8], cancel: &Cancel, persist: Option<&DeckState>,
) -> Result<(Vec<u8>, Vec<String>), Rejected> {
    let (version, file) = product;
    if let Some(state) = persist { state.check()?; }
    let pristine = record::internal(dir, "pristine", persist.is_some())?;
    let known = record.get(version).cloned();
    let found = version_file(&pristine, name, Some(version))?.map(|(_, file)| file);
    let file = known.as_ref().map(|v| v.file.clone()).or_else(|| found.clone()).unwrap_or_else(|| file.to_string());
    let own = read_file(&pristine.join(&file))?;
    if own.is_none() && found.is_some() {
        return Err(Rejected::Conflict(format!("v{version} 的留底文件名已变，请站主核对。")));
    }
    let lower = if own.is_some() { None } else if let Some(f) = known.as_ref().and_then(|v| v.pristine_from.clone()) {
        Some(f)
    } else {
        lower_pristine(dir, &pristine, name, record, version)?
    };
    let mut notices = Vec::new();
    if let Some(original) = own {
        if let Some(v) = &known && sha(&original) != v.pristine_sha {
            return Err(Rejected::Failed(format!("v{version} 的留底已变。")));
        }
        if let Some(v) = record.get_mut(version) {
            if !v.fingerprint.starts_with(PREFIX) { v.fingerprint = fingerprint(&original, cancel)?; }
            if v.adopted { notices.push(format!("v{version} 没有留底，比不出站主改过什么，先告诉站主")); }
        } else { record.upsert(Version::from_bytes(version, &file, &original, cancel)?); }
        return Ok((original, notices));
    }
    if let Some(lower) = lower {
        if version_number(name, &lower).is_none_or(|v| v >= version) || lower.contains(['/', '\\']) {
            return Err(Rejected::Invalid);
        }
        if let Some(original) = read_file(&pristine.join(&lower))? {
            let lower_v = version_number(name, &lower).unwrap();
            if let Some(v) = record.get(lower_v) && v.pristine_sha != sha(&original) {
                return Err(Rejected::Failed(format!("v{lower_v} 的留底已变。")));
            }
            let mut v = match known {
                Some(v) if v.pristine_from.as_deref() == Some(&lower) => {
                    if v.pristine_sha != sha(&original) { return Err(Rejected::Failed("借用的留底已变。".into())); }
                    v
                }
                Some(mut v) => {
                    v.pristine_sha = sha(&original);
                    v.fingerprint = fingerprint(&original, cancel)?;
                    v.same_as = None;
                    v.read_back = None;
                    v.reading = None;
                    v
                }
                None => Version::from_bytes(version, &file, &original, cancel)?,
            };
            if !v.fingerprint.starts_with(PREFIX) { v.fingerprint = fingerprint(&original, cancel)?; }
            v.file = file.clone();
            v.pristine_from = Some(lower);
            record.upsert(v);
            return Ok((original, notices));
        }
    }
    let original_sha = sha(bytes);
    let mut v = match record.get(version) {
        Some(v) if v.pristine_sha == original_sha => v.clone(),
        _ => {
            notices.push(format!("v{version} 没有留底，比不出站主改过什么，先告诉站主"));
            let mut v = match known {
                Some(mut v) => {
                    v.pristine_sha = original_sha;
                    v.fingerprint = fingerprint(bytes, cancel)?;
                    v.same_as = None;
                    v.read_back = None;
                    v.reading = None;
                    v
                }
                None => Version::from_bytes(version, &file, bytes, cancel)?,
            };
            v.adopted = true;
            v
        }
    };
    v.file = file.clone();
    if v.pristine_from.is_some() { v.adopted = true; }
    v.pristine_from = None;
    if v.adopted && notices.is_empty() {
        notices.push(format!("v{version} 没有留底，比不出站主改过什么，先告诉站主"));
    }
    if let Some(state) = persist {
        state.check()?;
        atomic(&pristine.join(&file), bytes)?;
    }
    record.upsert(v);
    Ok((bytes.to_vec(), notices))
}

pub(super) fn base(state: &mut DeckState, name: &str, record: &mut Record, version: u64, cancel: &Cancel, persist: bool) -> Result<Input, Rejected> {
    let dir = &state.dir;
    let (latest, file) = version_file(dir, name, None)?.ok_or_else(|| missing(version))?;
    if latest != version { return Err(Rejected::Refused(format!("最新是 v{latest}，照它改。"))); }
    let path = dir.join(&file);
    if crate::chat::opened::open_in_office(&path) { return Err(Rejected::Locked(version)); }
    let bytes = read_file(&path)?.ok_or_else(|| missing(version))?;
    let hash = sha(&bytes);
    let (original, mut notices) = match original(dir, name, record, (version, &file), &bytes, cancel, persist.then_some(&*state)) {
        Err(Rejected::Refused(_)) if !cancel.is_cancelled() => return Err(Rejected::Edited(version)),
        result => result?,
    };
    let v = record.get_mut(version).unwrap();
    if v.reading.as_ref().is_some_and(|r| r.user_sha != hash || r.original_sha != v.pristine_sha) {
        v.reading = None;
    }
    let allowed = v.pristine_sha == hash || v.same_as.as_ref() == Some(&hash) || v.read_back.as_ref() == Some(&hash);
    if !allowed && same(&original, &bytes, cancel) { v.same_as = Some(hash.clone()); }
    let allowed = allowed || v.same_as.as_ref() == Some(&hash);
    if persist {
        state.save(record)?;
    }
    if !allowed { return Err(Rejected::Edited(version)); }
    if let Some(missing) = record.versions.iter().map(|v| v.version).max().filter(|v| *v > latest) {
        notices.push(format!("v{missing} 不在了，这次照 v{latest} 改"));
    }
    Ok(Input { bytes, sha: hash, notices })
}

pub(super) fn missing(v: u64) -> Rejected {
    Rejected::Refused(format!("v{v} 的文件不在了（可能挪走或改了名）。放回去再改，或另起一份新稿。"))
}

pub(super) fn conflict(base: u64, rev: u64) -> Rejected {
    Rejected::Conflict(if rev == 0 {
        format!("起草时 v{base} 又变了，先读回 v{base}，再照它改。")
    } else {
        format!("起草以后 v{base} 又变了，草稿 r{rev} 留着。先读回 v{base}，看现有草稿，丢掉草稿，以 v{base} 为底把这几处重做。")
    })
}

pub(super) fn newer(latest: u64, rev: u64) -> Rejected {
    Rejected::Conflict(if rev == 0 {
        format!("最新是 v{latest}，先读回 v{latest}（如有改动），再照它改，或另起一份新稿。")
    } else {
        format!("最新是 v{latest}，草稿 r{rev} 留着。先读回 v{latest}（如有改动），看最新版和现有草稿，丢掉草稿，以 v{latest} 为底把这几处重做。")
    })
}

/// 返回本次核对的文件 SHA；交稿临界区只比 SHA、版本和锁文件。
pub(super) fn check(
    dir: &Path, name: &str, record: &Record, base: Option<&Base>, rev: u64,
    expected: (Option<&str>, Option<u64>), cancel: &Cancel,
) -> Result<Option<String>, Rejected> {
    // 跟随改名以后、甚至引擎运行期间，旧名的成品还可能同步到盘上。
    for old in &record.previous_names {
        if normalized(old) == normalized(name) { continue; }
        if let Some((version, file)) = version_file(dir, old, None)? {
            return Err(Rejected::Conflict(format!("发现旧稿名下迟到的 v{version}（{file}），先用 pith_decks 核对最新版。")));
        }
    }
    let files: Vec<_> = versions(dir, name)?.into_iter().filter(|(v, _)| Some(*v) != expected.1).collect();
    let Some(base) = base else {
        if let Some((latest, _)) = files.last() {
            return Err(newer(*latest, rev));
        }
        if !record.versions.is_empty() {
            return Err(Rejected::Conflict(if rev == 0 { "已有的稿在草稿上改，或换个名字。".into() }
                else { format!("已有版本，草稿 r{rev} 留着。") }));
        }
        return Ok(None);
    };
    if let Some((latest, _)) = files.last() && *latest > base.version {
        return Err(newer(*latest, rev));
    }
    let (_, file) = files.iter().find(|(v, _)| *v == base.version).ok_or_else(|| missing(base.version))?;
    let path = dir.join(file);
    if crate::chat::opened::open_in_office(&path) { return Err(Rejected::Locked(base.version)); }
    let bytes = read_file(&path)?.ok_or_else(|| missing(base.version))?;
    let hash = sha(&bytes);
    if let Some(expected) = expected.0 {
        if expected != hash { return Err(conflict(base.version, rev)); }
    } else {
        if base.copy.contains(['/', '\\']) { return Err(Rejected::Invalid); }
        let original = checked(&record::internal(dir, "draft", false)?.join(&base.copy), &base.sha)?;
        if hash != base.sha && !same(&original, &bytes, cancel) { return Err(conflict(base.version, rev)); }
    }
    Ok(Some(hash))
}

/// 列状态不认领留底，也不改变读回进度。
pub(super) fn status(dir: &Path, name: &str, record: &Record, version: u64, file: &str, cancel: &Cancel) -> Result<&'static str, Rejected> {
    let path = dir.join(file);
    if crate::chat::opened::open_in_office(&path) { return Ok("PowerPoint 开着"); }
    let bytes = read_file(&path)?.ok_or(Rejected::Missing)?;
    let hash = sha(&bytes);
    let known = record.get(version);
    if known.is_some_and(|v| v.read_back.as_deref() == Some(&hash)) { return Ok("读回过"); }
    let pristine = record::internal(dir, "pristine", false)?;
    let found = version_file(&pristine, name, Some(version))?.map(|(_, file)| file);
    let own = known.map(|v| v.file.as_str()).or(found.as_deref()).unwrap_or(file);
    let original = if let Some(bytes) = read_file(&pristine.join(own))? {
        Some(bytes)
    } else {
        let lower = if let Some(f) = known.and_then(|v| v.pristine_from.clone()) {
            Some(f)
        } else {
            lower_pristine(dir, &pristine, name, record, version)?
        };
        match lower {
            Some(f) if !f.contains(['/', '\\']) => read_file(&pristine.join(f))?,
            _ => None,
        }
    };
    if let Some(original) = original {
        if known.is_some_and(|v| v.pristine_sha != sha(&original)) {
            return Err(Rejected::Failed(format!("v{version} 的留底已变。")));
        }
        if known.is_some_and(|v| v.same_as.as_ref() == Some(&hash)) || hash == sha(&original) || same(&original, &bytes, cancel) {
            return Ok("原样");
        }
        return Ok("站主改过没读回");
    }
    Ok("没有留底")
}
