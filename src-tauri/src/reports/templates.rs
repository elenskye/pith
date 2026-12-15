//! Studio 里的报告模板。原生由 Pith 恢复，派生另存。

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use engine_word::{Document, NS_R, create, neutral::Doc, xml::{self, El, Node, unescape}};
use pith_word::report::templates::{self, TEMPLATE_MAIN};
use serde::Serialize;

use crate::{Studio, notes::WriteGuard, studio_index};

pub(crate) use pith_word::report::templates::NATIVE;

const CUSTOM: &str = "docProps/custom.xml";
const CUSTOM_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/custom-properties";
const VT: &str = "http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes";
const TYPES: &str = "[Content_Types].xml";
const DOCUMENT_MAIN: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";

#[derive(Debug, Serialize)]
pub(crate) struct TemplateInfo {
    pub(crate) name: String,
    pub(crate) folder: String,
    pub(crate) native: bool,
    pub(crate) version: Option<u32>,
    pub(crate) base: Option<String>,
    pub(crate) base_version: Option<u32>,
    pub(crate) outdated: bool,
    pub(crate) broken: bool,
}

pub(crate) fn native_skill(folder: &str) -> bool {
    NATIVE.iter().any(|entry| entry.1 == folder)
}

pub(crate) fn ensure_native(studio: &Studio) -> Result<(), String> {
    if !studio.root.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Err("Studio 请用实际文件夹。".into());
    }
    let _guard = WriteGuard::take(studio)?;
    let seed = || -> io::Result<()> {
        let root = studio.skills();
        for (name, folder, _) in NATIVE {
            let dir = root.join(folder);
            for path in [&root, &dir] {
                match fs::create_dir(path) {
                    Ok(()) => {}
                    Err(e) if e.kind() == ErrorKind::AlreadyExists && path.symlink_metadata()?.is_dir() => {}
                    Err(e) => return Err(e),
                }
            }
            let skill = match folder {
                "pith-thesis" => include_str!("../pith_tools/skills/pith-thesis.md"),
                "pith-survey" => include_str!("../pith_tools/skills/pith-survey.md"),
                _ => unreachable!(),
            };
            let dotx = templates::native(name).unwrap();
            for (path, bytes) in [(dir.join("SKILL.md"), skill.as_bytes()), (dir.join(format!("{name}.dotx")), &dotx)] {
                let readonly = Permissions::from_mode(0o444);
                match path.symlink_metadata() {
                    Ok(meta) if meta.is_file() => {
                        let mut file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(&path)?;
                        let mut old = Vec::new();
                        file.read_to_end(&mut old)?;
                        if old != bytes {
                            file.set_permissions(Permissions::from_mode(0o644))?;
                            let written = OpenOptions::new().write(true).truncate(true)
                                .custom_flags(libc::O_NOFOLLOW).open(&path).and_then(|mut file| file.write_all(bytes));
                            let locked = file.set_permissions(readonly);
                            written.and(locked)?;
                        } else if meta.permissions().mode() & 0o777 != 0o444 {
                            file.set_permissions(readonly)?;
                        }
                    }
                    Ok(_) => return Err(io::Error::other("原生模板和技能请用实际文件。")),
                    Err(e) if e.kind() == ErrorKind::NotFound => {
                        let mut file = OpenOptions::new().write(true).create_new(true).open(&path)?;
                        let written = file.write_all(bytes);
                        let locked = file.set_permissions(readonly);
                        written.and(locked)?;
                    }
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(())
    };
    seed().map_err(|e| format!("存不了原生报告模板：{e}"))
}

fn paths(studio: &Studio) -> io::Result<Vec<PathBuf>> {
    let root = studio.skills();
    if !root.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Ok(Vec::new());
    }
    let mut paths = Vec::new();
    for dir in fs::read_dir(root)? {
        let dir = dir?;
        if !dir.file_type()?.is_dir() {
            continue;
        }
        for file in fs::read_dir(dir.path())? {
            let file = file?;
            let path = file.path();
            if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("dotx")) {
                paths.push(path);
            }
        }
    }
    Ok(paths)
}

pub(super) fn load(studio: &Studio, name: &str) -> Result<Vec<u8>, &'static str> {
    let unreadable = "打不开排版模板。";
    let mut found = None;
    for path in paths(studio).map_err(|_| unreadable)? {
        if path.file_stem().is_some_and(|stem| stem == name)
            && path.symlink_metadata().is_ok_and(|meta| meta.is_file())
            && found.replace(path).is_some()
        {
            return Err("找到多个同名的排版模板。");
        }
    }
    let path = found.ok_or("找不到排版模板。")?;
    fs::read(path).map_err(|_| unreadable)
}

pub(crate) fn list(studio: &Studio) -> Vec<TemplateInfo> {
    if let Err(e) = ensure_native(studio) {
        eprintln!("{e}");
    }
    list_with_versions(studio, &NATIVE)
}

pub(super) fn list_with_versions(studio: &Studio, natives: &[(&str, &str, u32)]) -> Vec<TemplateInfo> {
    let mut all = Vec::new();
    for path in paths(studio).unwrap_or_default() {
        let (Some(name), Some(folder)) = (
            path.file_stem().and_then(|s| s.to_str()),
            path.parent().and_then(Path::file_name).and_then(|s| s.to_str()),
        ) else { continue };
        if !path.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
            continue;
        }
        let bytes = fs::read(&path);
        let props = bytes.as_deref().map(template_props).unwrap_or_default();
        let broken = bytes.ok().is_none_or(|template| {
            create::docx(&Doc::default(), &create::Options { template: Some(template), ..Default::default() }).is_err()
        });
        let version = natives.iter().find(|entry| entry.0 == name && entry.1 == folder).map(|entry| entry.2);
        let base = props.get("PithBase").cloned();
        let base_version = props.get("PithBaseVersion").and_then(|value| value.parse().ok());
        all.push(TemplateInfo {
            name: name.into(), folder: folder.into(), native: version.is_some(), version,
            outdated: newer_base(&props, natives).is_some(), base, base_version, broken,
        });
    }
    all.sort_by(|a, b| (&a.name, &a.folder).cmp(&(&b.name, &b.folder)));
    all
}

pub(super) fn newer_base<'a>(props: &'a BTreeMap<String, String>, natives: &[(&str, &str, u32)]) -> Option<(&'a str, u32, u32)> {
    let base = props.get("PithBase")?;
    let old = props.get("PithBaseVersion")?.parse().ok()?;
    let current = natives.iter().find(|entry| entry.0 == base)?.2;
    (old < current).then_some((base.as_str(), old, current))
}

pub(super) fn template_props(bytes: &[u8]) -> BTreeMap<String, String> {
    let Ok(mut zip) = zip::ZipArchive::new(io::Cursor::new(bytes)) else { return BTreeMap::new() };
    let Ok(mut part) = zip.by_name(CUSTOM) else { return BTreeMap::new() };
    let mut xml = String::new();
    if part.read_to_string(&mut xml).is_err() {
        return BTreeMap::new();
    }
    let Ok(tree) = roxmltree::Document::parse(&xml) else { return BTreeMap::new() };
    tree.root_element().children().filter(|node| node.has_tag_name((CUSTOM_NS, "property")))
        .filter_map(|node| {
            let name = node.attribute("name")?;
            let value = node.children().find(|child| child.has_tag_name((VT, "lpwstr")))?;
            Some((name.into(), value.text().unwrap_or_default().into()))
        }).collect()
}

pub(crate) fn derive(studio: &Studio, base: &str, name: &str, source: &Path) -> Result<TemplateInfo, String> {
    let (_, folder, version) = NATIVE.into_iter().find(|entry| entry.0 == base)
        .ok_or("派生须选一套原生模板。")?;
    if name != name.trim() || name.chars().count() > 60 || name.starts_with('.') || name.contains(['/', '\\'])
        || name.chars().any(char::is_control)
        || !name.strip_prefix(base).and_then(|s| s.strip_prefix('-')).is_some_and(|s| !s.trim().is_empty())
    {
        return Err(format!("模板名须以「{base}-」开头，后面有名字，限 60 字，不含斜杠和控制字符。"));
    }
    let rel = source.to_str().filter(|s| !s.contains('\0') && studio.abs(s).is_some())
        .ok_or("请用 Studio 内的相对路径。")?;
    if !source.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("docx") || ext.eq_ignore_ascii_case("dotx")) {
        return Err("来源须是 .docx 或 .dotx。".into());
    }
    ensure_native(studio)?;
    let _guard = WriteGuard::take(studio)?;
    let duplicate = || format!("已经有一份叫「{name}」的模板。");
    if paths(studio).map_err(crate::common::err)?.iter().any(|p| p.file_stem().is_some_and(|stem| stem == name)) {
        return Err(duplicate());
    }
    let (path, _) = studio_index::current(studio, rel).map_err(crate::common::err)?
        .filter(|(_, meta)| meta.is_file()).ok_or("找不到来源文件，或路径含软链接。")?;
    let mut file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path).map_err(crate::common::err)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(crate::common::err)?;
    let doc = Document::open(&bytes).map_err(|e| format!("打不开来源 Word：{e}"))?;
    let main = format!("/{}", doc.main_part());
    let mut pkg = doc.into_package();

    let mut types = xml::parse(&pkg.get_str(TYPES).map_err(crate::common::err)?).map_err(crate::common::err)?;
    let main = types.root.els_mut().find(|el| {
        el.local() == "Override" && el.attr("PartName").is_some_and(|part| unescape(part) == main)
    }).filter(|el| matches!(el.attr("ContentType"), Some(DOCUMENT_MAIN | TEMPLATE_MAIN)))
        .ok_or("来源须是无宏的 .docx 或 .dotx。")?;
    main.set_attr("ContentType", TEMPLATE_MAIN);
    let custom_type = "application/vnd.openxmlformats-officedocument.custom-properties+xml";
    if let Some(el) = types.root.els_mut().find(|el| {
        el.local() == "Override" && el.attr("PartName") == Some("/docProps/custom.xml")
    }) {
        el.set_attr("ContentType", custom_type);
    } else {
        let prefix = types.root.prefix();
        let tag = if prefix.is_empty() { "Override".into() } else { format!("{prefix}:Override") };
        types.root.children.push(Node::El(El::new(tag).with_attr("PartName", "/docProps/custom.xml").with_attr("ContentType", custom_type)));
    }
    pkg.set(TYPES, types.to_xml().into_bytes());

    let root_rels = "_rels/.rels";
    let custom_rel = format!("{NS_R}/custom-properties");
    let mut rels = xml::parse(&pkg.get_str(root_rels).map_err(crate::common::err)?).map_err(crate::common::err)?;
    let old_custom = if let Some(el) = rels.root.els_mut().find(|el| el.attr("Type") == Some(&custom_rel)) {
        let old = el.attr("Target").map(|s| unescape(s.trim_start_matches('/')));
        el.set_attr("Target", CUSTOM);
        el.remove_attr("TargetMode");
        old
    } else {
        let id = (1..).map(|i| format!("rIdPith{i}"))
            .find(|id| !rels.root.els().any(|el| el.attr("Id") == Some(id))).unwrap();
        let prefix = rels.root.prefix();
        let tag = if prefix.is_empty() { "Relationship".into() } else { format!("{prefix}:Relationship") };
        rels.root.children.push(Node::El(El::new(tag).with_attr("Id", &id).with_attr("Type", &custom_rel).with_attr("Target", CUSTOM)));
        None
    };
    pkg.set(root_rels, rels.to_xml().into_bytes());

    let old_custom = old_custom.as_deref().filter(|part| pkg.get(part).is_some()).unwrap_or(CUSTOM);
    let properties = if pkg.get(old_custom).is_some() {
        pkg.get_str(old_custom).map_err(crate::common::err)?
    } else {
        format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Properties xmlns="{CUSTOM_NS}" xmlns:vt="{VT}"/>"#)
    };
    let mut props = xml::parse(&properties).map_err(|e| format!("来源的自定义属性有误：{e}"))?;
    if props.root.local() != "Properties" || props.ns.get(props.root.prefix()).is_none_or(|ns| ns != CUSTOM_NS) {
        return Err("来源的自定义属性有误。".into());
    }
    let root_has_vt = match props.ns.get("vt").map(String::as_str) {
        Some(VT) => true,
        None => {
            props.root.set_attr("xmlns:vt", VT);
            true
        }
        Some(_) => false,
    };
    props.root.children.retain(|node| !matches!(node, Node::El(el) if el.local() == "property"
        && matches!(el.attr("name"), Some("PithTemplate" | "PithVersion" | "PithBase" | "PithBaseVersion"))));
    let mut pid = props.root.els().filter_map(|el| el.attr("pid")?.parse::<u32>().ok()).max().unwrap_or(1).max(1);
    let defaults = template_props(&templates::native(base).unwrap());
    let prefix = props.root.prefix();
    let property = if prefix.is_empty() { "property".into() } else { format!("{prefix}:property") };
    let base_version = version.to_string();
    for (key, value) in [
        ("PithBase", base), ("PithBaseVersion", base_version.as_str()),
        ("PithCite", &defaults["PithCite"]), ("PithTitle", &defaults["PithTitle"]),
    ] {
        if props.root.els().any(|el| el.attr("name") == Some(key)) {
            continue;
        }
        pid = pid.checked_add(1).ok_or("来源的自定义属性编号已用尽。")?;
        let mut el = El::new(&property).with_attr("name", key).with_attr("pid", &pid.to_string())
            .with_attr("fmtid", "{D5CDD505-2E9C-101B-9397-08002B2CF9AE}");
        let mut text = El::new("vt:lpwstr");
        if !root_has_vt {
            text.set_attr("xmlns:vt", VT);
        }
        text.children.push(Node::Raw(xml::escape_text(value)));
        el.children.push(Node::El(text));
        props.root.children.push(Node::El(el));
    }
    pkg.set(CUSTOM, props.to_xml().into_bytes());
    let bytes = pkg.write().map_err(crate::common::err)?;
    create::docx(&Doc::default(), &create::Options { template: Some(bytes.clone()), ..Default::default() })
        .map_err(|e| format!("来源用不了作模板：{e}"))?;

    let dir = studio.skills().join(folder);
    let temp = dir.join(format!(".pith-template-{}.tmp", crate::common::new_uid()?));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&temp).map_err(crate::common::err)?;
    let written = file.write_all(&bytes);
    drop(file);
    let saved = written.and_then(|()| fs::hard_link(&temp, dir.join(format!("{name}.dotx"))));
    let _ = fs::remove_file(temp);
    saved.map_err(|e| if e.kind() == ErrorKind::AlreadyExists { duplicate() } else { format!("存不了派生模板：{e}") })?;
    Ok(TemplateInfo {
        name: name.into(), folder: folder.into(), native: false, version: None,
        base: Some(base.into()), base_version: Some(version), outdated: false, broken: false,
    })
}
