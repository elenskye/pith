use serde_json::{Value, json};
use super::{Ctx, Failure, Out};
use crate::decks::{self, Who, Rejected, readback::ReadbackArgs};

fn rejected(e: Rejected) -> Failure { Failure::Rejected(e.to_string()) }

pub(super) fn list(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let studio = ctx.state.studio();
    let data = crate::net::linked(ctx.cancel(), |cancel| match args["deck"].as_str() {
        Some(deck) => decks::status(&studio, deck, cancel),
        None => decks::list(&studio, cancel).map(|decks| json!({"decks": decks})),
    }).map_err(rejected)?;
    Ok(Out { text: serde_json::to_string_pretty(&data).unwrap(), data })
}

pub(super) fn write(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let model = ctx.model(args);
    let who = Who { client: &ctx.client.name, model: &model, merge: &[] };
    let (path, rev, log) = crate::net::linked(ctx.cancel(), |cancel| decks::text::write(
        &ctx.state.paths.root, &ctx.state.studio(), who, args["deck"].as_str().unwrap(),
        args["file"].as_str().unwrap(), args["markdown"].as_str().unwrap(), args["rev"].as_str(), cancel,
    )).map_err(rejected)?;
    Ok(Out { text: format!("已存 `{path}`（rev: {rev}）。"), data: json!({"path":path,"rev":rev}) }.with_log(ctx, log))
}

pub(super) fn readback(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let enabled = ctx.state.with_db(|c| super::access::enabled_tools(c, ctx.client.family))
        .map_err(Failure::Rejected)?.iter().any(|s| s.name == "pith_deck_readback");
    if !enabled { return Err(Failure::Rejected("pith_deck_readback 已关闭。".into())); }
    let catalogs = super::engine::Catalogs::new(ctx.state);
    if !catalogs.get(ctx.client.family).is_some_and(|c| c.tools.iter().any(|s| s.name == "ppt_readback")) {
        return Err(Failure::Rejected("ppt_readback 已关闭或不可用。".into()));
    }
    let mut req = ReadbackArgs { version: args["version"].as_u64(), limit: args["limit"].as_u64().map(|n| n as usize),
        after: args["after"].as_str().map(str::to_string) };
    // 放不进这次对话的单份上限：每节少列几条再读（引擎默认每节 100 条）
    let out = loop {
        match crate::net::linked(ctx.cancel(), |cancel| decks::readback::read(&ctx.state.studio(), args["deck"].as_str().unwrap(), &req, cancel, || ctx.deliver_readback())) {
            Err(Rejected::Refused(m)) if m == decks::readback::TOO_LONG && req.limit.unwrap_or(100) > 1 => req.limit = Some(req.limit.unwrap_or(100) / 2),
            other => break other,
        }
    }.map_err(rejected)?;
    Ok(Out { text: out.text, data: out.data })
}

pub(super) fn publish(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let model = ctx.model(args);
    let who = Who { client: &ctx.client.name, model: &model, merge: &[] };
    let studio = ctx.state.studio();
    if args["action"] == "import" {
        let raw = args["file"].as_str().ok_or_else(|| Failure::Invalid("缺少 file。".into()))?;
        let path = source(ctx, &studio, raw)?;
        if studio.in_decks(&path) { return Err(Failure::Rejected("已经是稿了，照它改。".into())); }
        if crate::chat::opened::open_in_office(&path) {
            return Err(Failure::Rejected("请先在 PowerPoint 里保存并关掉来源文件。".into()));
        }
        let bytes = decks::read_file(&path).map_err(rejected)?.ok_or_else(|| rejected(Rejected::Missing))?;
        let deck = args["deck"].as_str().ok_or_else(|| Failure::Invalid("缺少 deck。".into()))?;
        let result = crate::net::linked(ctx.cancel(), |cancel| decks::publish::import(&ctx.state.paths.root, &studio, who, deck, &bytes, cancel)).map_err(rejected)?;
        return Ok(Out { text: format!("已导入 `{}`。", result.reference),
            data: json!({"path":result.reference,"version":result.version}) }.with_log(ctx, Some(result.entry)));
    }
    let reference = args["draft"].as_str().ok_or_else(|| Failure::Invalid("缺少 draft。".into()))?;
    if args["action"] == "discard" {
        let log = crate::net::linked(ctx.cancel(), |cancel| decks::draft::discard(&ctx.state.paths.root, &studio, who, reference, cancel)).map_err(rejected)?;
        return Ok(Out { text: format!("已丢掉草稿 `{reference}`。"), data: json!({"draft":reference}) }.with_log(ctx, Some(log)));
    }
    let result = crate::net::linked(ctx.cancel(), |cancel| decks::publish::run(&ctx.state.paths.root, &studio, who, reference, cancel)).map_err(rejected)?;
    // 没存大纲的提一句：下一次接着做的（别的 Agent）靠它，不挡交稿
    let outline = std::path::Path::new(&result.reference).parent().map(|dir| studio.root.join(dir).join("大纲.md"));
    let hint = if outline.is_some_and(|p| !p.exists()) { "还没有 `大纲.md`：用 pith_deck_write 存下。" } else { "" };
    Ok(Out { text: format!("已交稿，存为 `{}`。{hint}", result.reference),
        data: json!({"path":result.reference,"version":result.version}) }.with_log(ctx, Some(result.entry)))
}

/// 动作参数在权限确认前查齐。
pub(super) fn validate(name: &str, args: &Value) -> Result<(), Failure> {
    let required: &[&str] = match (name, args["action"].as_str()) {
        ("pith_deck_publish", Some("import")) => &["deck", "file"],
        ("pith_deck_publish", _) => &["draft"],
        ("pith_deck_style", Some("derive")) => &["file", "name"],
        ("pith_deck_style", Some("prefer")) => &["text"],
        _ => &[],
    };
    for key in required {
        if args[*key].as_str().is_none_or(|s| s.trim().is_empty() && *key != "text") {
            return Err(Failure::Invalid(format!("缺少 {key}。")));
        }
    }
    if name == "pith_deck_publish" {
        if args["action"] == "import" {
            decks::name_arg(args["deck"].as_str().unwrap_or_default()).map_err(rejected)?;
        } else {
            let (_, file) = decks::split_ref(args["draft"].as_str().unwrap_or_default()).map_err(rejected)?;
            if decks::draft_number(file).is_none() { return Err(Failure::Invalid("draft 须为草稿引用。".into())); }
        }
    }
    if name == "pith_deck_style" && args["action"] == "derive" {
        template_name(args["name"].as_str().unwrap_or_default())?;
    }
    Ok(())
}

fn source(ctx: &Ctx<'_>, studio: &crate::Studio, raw: &str) -> Result<std::path::PathBuf, Failure> {
    let path = if let Some(host) = ctx.host {
        host.deck_file(raw)
    } else {
        super::engine::input_file(studio, &crate::project::home(), raw, ctx.origin == super::Origin::Cloud).map(|(p, _)| p)
    }.map_err(Failure::Rejected)?;
    if !path.is_file() { return Err(Failure::Rejected("来源须为普通文件。".into())); }
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pptx")) {
        return Err(Failure::Rejected("只收 .pptx 文件。".into()));
    }
    Ok(path)
}

fn template_name(raw: &str) -> Result<String, Failure> {
    let name = raw.trim();
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', '\0']) {
        return Err(Failure::Invalid("name 须为单段母版名。".into()));
    }
    let name = if std::path::Path::new(name).extension().is_some_and(|e| e.eq_ignore_ascii_case("pptx") || e.eq_ignore_ascii_case("potx")) {
        std::path::Path::new(name).file_stem().unwrap().to_string_lossy().into_owned()
    } else { name.into() };
    if decks::normalized(&name) == decks::normalized("Pith 默认") {
        return Err(Failure::Rejected("内置母版不可替换。".into()));
    }
    Ok(name)
}

pub(super) fn style(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    use std::{fs, io::Write as _};
    use crate::notes::{self, LogEntry};
    let studio = ctx.state.studio();
    decks::templates::ensure(&studio).map_err(Failure::Rejected)?;
    let dir = studio.root.join(decks::templates::FOLDER);
    let pref = studio.skills().join("pith-ppt/偏好.md");
    let derived = if args["action"] == "derive" {
        let input = source(ctx, &studio, args["file"].as_str().unwrap_or_default())?;
        let bytes = decks::read_file(&input).map_err(rejected)?.ok_or_else(|| rejected(Rejected::Missing))?;
        crate::net::linked(ctx.cancel(), |cancel| {
            let doc = engine_ppt::Document::open(bytes.as_slice(), &engine_ppt::Open { cancel: Some(cancel.clone()), ..Default::default() })
                .map_err(|e| Failure::Rejected(e.to_string()))?;
            if doc.format() != engine_ppt::Format::Pptx || engine_ppt::template::info(&doc).layouts.is_empty() {
                return Err(Failure::Rejected("来源须是有版式的 .pptx。".into()));
            }
            Ok(())
        })?;
        Some(bytes)
    } else { None };
    let _guard = if args["action"] == "list" { None } else { Some(notes::WriteGuard::take_unless(&studio, ctx.cancel()).map_err(Failure::Rejected)?) };
    let old = match pref.symlink_metadata() {
        Ok(m) if m.is_file() => Some(fs::read_to_string(&pref).map_err(|e| Failure::Rejected(e.to_string()))?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        _ => return Err(Failure::Rejected("偏好须为普通文件。".into())),
    };
    let templates = fs::read_dir(&dir).map_err(|e| Failure::Rejected(e.to_string()))?.collect::<Result<Vec<_>, _>>().map_err(|e| Failure::Rejected(e.to_string()))?;
    if args["action"] == "list" {
        let mut items = Vec::new();
        for e in templates {
            let path = e.path();
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pptx") || e.eq_ignore_ascii_case("potx")) { continue; }
            let file = e.file_name().to_string_lossy().into_owned();
            let count = e.file_type().ok().filter(|t| t.is_file()).and_then(|_| fs::read(&path).ok()).and_then(|b| engine_ppt::Document::open(b, &engine_ppt::Open::default()).ok())
                .map(|d| engine_ppt::template::info(&d).layouts.len());
            items.push(json!({"name":file,"path":studio.rel(&path),"builtin":file=="Pith 默认.pptx","layouts":count,"broken":count.is_none_or(|n| n==0)}));
        }
        items.sort_by(|a,b| a["name"].as_str().cmp(&b["name"].as_str()));
        let data = json!({"templates":items,"preference":old.unwrap_or_default()});
        return Ok(Out { text: data.to_string(), data });
    }
    let model = ctx.model(args);
    let path = if args["action"] == "derive" {
        let name = template_name(args["name"].as_str().unwrap_or_default())?;
        if templates.iter().any(|e| {
            let path = e.path();
            path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pptx") || e.eq_ignore_ascii_case("potx"))
                && path.file_stem().is_some_and(|n| decks::normalized(&n.to_string_lossy()) == decks::normalized(&name))
        }) { return Err(Failure::Rejected("已有同名母版，请换个名字。".into())); }
        dir.join(format!("{name}.pptx"))
    } else { pref.clone() };
    let rel = studio.rel(&path).ok_or_else(|| Failure::Rejected("样式路径不对。".into()))?;
    let id = crate::common::new_uid().map_err(Failure::Rejected)?;
    let mut entry = LogEntry { id: id.clone(), at: crate::text::now_iso(), action: if args["action"] == "derive" || old.is_none() { "create" } else { "update" }.into(),
        kind: "skill".into(), path: rel.clone(), title: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        client: ctx.client.name.clone(), model, note: None, deleted: false, skill_manual: None, round: None, undoes: None, merged: None, hashes: Default::default() };
    if let Some(bytes) = derived {
        let shot = crate::project::undo::before_write(&ctx.state.paths.root, &studio, &studio.skills()).map_err(Failure::Rejected)?
            .ok_or_else(|| Failure::Rejected("没有可用的文件快照。".into()))?;
        let mut journal = notes::log::open(&studio).map_err(Failure::Rejected)?;
        let stage = dir.join(format!(".derive-{id}.pith-write.tmp"));
        ctx.go_on()?;
        let mut file = fs::File::create_new(&stage).map_err(|e| Failure::Rejected(e.to_string()))?;
        let mut linked = false;
        let result = (|| {
            file.write_all(&bytes).and_then(|()| file.sync_all()).map_err(|e| e.to_string())?;
            ctx.go_on().map_err(|_| "已取消。".to_string())?;
            fs::hard_link(&stage, &path).map_err(|e| e.to_string())?;
            linked = true;
            entry.round = shot.capture().filter(|r| r.files.len() == 1 && r.files[0].path == rel.trim_start_matches("Skills/"));
            let round = entry.round.as_ref().ok_or("这次改动没拍进快照。")?;
            if !shot.captured_bytes(round, rel.trim_start_matches("Skills/"), &bytes) {
                return Err("母版已被修改，请先核对。".into());
            }
            notes::log::append(&mut journal, &entry)
        })();
        if let Err(e) = result {
            use std::os::unix::fs::MetadataExt;
            if linked && let (Ok(created), Ok(current)) = (file.metadata(), path.symlink_metadata())
                && created.ino() == current.ino() && created.dev() == current.dev()
                && decks::read_file(&path).is_ok_and(|b| b.as_deref() == Some(bytes.as_slice())) {
                let _ = fs::remove_file(&path);
            }
            let _ = fs::remove_file(&stage);
            return Err(Failure::Rejected(e));
        }
        let _ = fs::remove_file(&stage);
    } else {
        let before = old.as_deref().unwrap_or_default();
        let text = args["text"].as_str().unwrap_or_default();
        let next = if let Some(needle) = args["old"].as_str() {
            if needle.is_empty() || before.matches(needle).count() != 1 { return Err(Failure::Rejected("old 须在原文中恰好出现一次。".into())); }
            before.replacen(needle, text, 1)
        } else if before.is_empty() { text.into() } else { format!("{before}{}{text}", if before.ends_with('\n') { "" } else { "\n" }) };
        if next == before && old.is_some() { return Ok(Out { text: "偏好没有变化。".into(), data: json!({"path":rel}) }); }
        notes::commit_files(&ctx.state.paths.root, &studio, &studio.skills(), &[notes::Write {
            old: old.as_ref().map(|_| path.clone()), target: path, text: Some(next), expected: Some(old),
        }], entry, true, ctx.cancel()).map_err(String::from).map_err(|e| Failure::Rejected(if e.contains("暂存目录：") { "写入失败，部分文件未能恢复。".into() } else { e }))?;
    }
    Ok(Out { text: format!("已存 `{rel}`。"), data: json!({"path":rel}) }.with_log(ctx, Some(id)))
}
