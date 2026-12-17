//! 各家 Agent 经 MCP 读引擎清单和调用工具。

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use engine_core::call::{ToolError, Zeroizing};
use engine_core::overrides::{Override, Overrides};
use engine_core::runtime::{Attachment, Called, Context, Engine, Options};
use engine_core::spend::Ledger;
use engine_core::tool::{Confirm, Cost, ToolSpec, Writes};
use serde_json::{Value, json};

use super::{Ctx, Family, Origin};
use crate::agent::secret::{ApiKey, Secret};
use crate::engines::{self, CALL_TIMEOUT, MAX_IMAGES, MAX_SIDE, SAVE_AS};
use crate::{AppState, Studio, agent, common::err, gateway, project, studio_index};

const WRITE_NOTE: &str = "新文件存到 save_as（绝对路径或 Studio 相对路径，不能是已有文件）。不填就存进 Studio/Projects/Pith 引擎/。原文件不动。";
const MATHPIX_NOTE: &str =
    "识别附件存到 save_as 指定的已有文件夹（绝对路径或 Studio 相对路径）。不填就存进 Studio/Projects/Pith 引擎/。";
const CLOUD_PATH: &str = "云端只能用 Studio 里的文件。";

pub(crate) struct Catalogs {
    real: bool,
    ledger: Option<String>,
    switches: Option<PathBuf>,
    cache: Mutex<Cache>,
}

#[derive(Default)]
struct Cache {
    stamp: Stamp,
    families: BTreeMap<&'static str, Option<Arc<Catalog>>>,
}

/// 清单缓存认的东西：开关文件的内容，`engine` 二进制的位置、大小、inode 和修改时间。哪样变了都重读
#[derive(Default, PartialEq, Debug)]
struct Stamp {
    switches: Option<Vec<u8>>,
    engine: Option<(PathBuf, u64, u64, Option<SystemTime>)>,
}

fn stamp(switches: Option<&Path>, engine: Option<&Path>) -> Stamp {
    use std::os::unix::fs::MetadataExt;
    Stamp {
        switches: switches.and_then(|p| fs::read(p).ok()),
        engine: engine.and_then(|p| {
            let meta = fs::metadata(p).ok()?;
            Some((p.to_path_buf(), meta.len(), meta.ino(), meta.modified().ok()))
        }),
    }
}

pub(super) struct Catalog {
    engine: Engine,
    pub(super) tools: Vec<ToolSpec>,
    overrides: Overrides,
}

impl Catalogs {
    pub(crate) fn new(state: &AppState) -> Self {
        let real = agent::use_real_model();
        let ledger = engines::ledger_of(&state.paths.root, real);
        let switches = match ledger.as_deref() {
            None => Ledger::Shared,
            Some("off") => Ledger::Off,
            Some(base) => Ledger::At(base.into()),
        }
        .base()
        .map(|base| base.join("engine/callers.json"));
        Self {
            real,
            ledger,
            switches,
            cache: Mutex::default(),
        }
    }

    pub(super) fn get(&self, family: Family) -> Option<Arc<Catalog>> {
        #[cfg(test)]
        if std::env::var_os("PITH_SKIP_ENGINE_TESTS").is_some() {
            return None;
        }
        let mut cache = self.cache.lock().unwrap();
        let program = Engine::find().map(|e| e.program);
        let now = stamp(self.switches.as_deref(), program.as_deref());
        if cache.stamp != now {
            cache.stamp = now;
            cache.families.clear();
        }
        cache
            .families
            .entry(family.slug())
            .or_insert_with(|| match self.load(family) {
                Ok(catalog) => Some(Arc::new(catalog)),
                Err(e) => {
                    eprintln!("MCP 读不了 {} 的引擎工具：{e}", family.label());
                    None
                }
            })
            .clone()
    }

    fn load(&self, family: Family) -> Result<Catalog, String> {
        let (engine, _) = engines::installed()?;
        let mut context = self.context(family);
        let manifest = engine.manifest(&context)?;
        let quote_on = manifest.get(engines::MATHPIX_QUOTE).is_some();
        for t in manifest.tools {
            let spec = t.spec;
            let local_only = engines::LOCAL_ONLY.contains(&spec.name.as_str());
            let allowed = if family == Family::Pith {
                engines::pith_offers(&spec.name, &spec.cost, self.real, quote_on)
                    && spec.effects.writes == Writes::None
            } else {
                engines::external_offers(&spec.name, &spec.cost, self.real, quote_on)
            };
            let mut change = Override::default();
            if allowed {
                let note = save_note(&spec);
                let mut description = spec.description;
                let props = &spec.params["properties"];
                if engines::file_fields(&spec.name)
                    .iter()
                    .any(|key| props.get(key).is_some())
                {
                    description.push_str(" 本机可用绝对路径或 Studio 相对路径，云端只认 Studio 里的文件。");
                }
                if let Some(note) = note {
                    description.push(' ');
                    description.push_str(note);
                }
                if local_only {
                    description.push_str(" 这里只在本机抓，不走付费来源。");
                }
                if spec.name == "pdf_read" {
                    let mut defaults = engines::obj(json!({ "images": false }));
                    let mut limits = serde_json::Map::new();
                    for (key, cap) in [("max_images", MAX_IMAGES), ("max_side", MAX_SIDE)] {
                        if let Some(param) = props.get(key) {
                            let max = param["maximum"].as_u64().map_or(cap, |max| max.min(cap));
                            limits.insert(key.into(), json!({ "maximum": max }));
                            if let Some(default) = param["default"].as_u64() {
                                defaults.insert(key.into(), json!(default.min(max)));
                            }
                        }
                    }
                    change.defaults = Some(defaults);
                    change.limits = Some(limits);
                }
                change.description = Some(description);
            } else {
                change.disabled = true;
            }
            context.overrides.insert(spec.name, change);
        }
        let tools = engine
            .manifest(&context)?
            .tools
            .into_iter()
            .map(|t| t.spec)
            .filter(|s| {
                context
                    .overrides
                    .get(&s.name)
                    .is_some_and(|change| !change.disabled)
            })
            .map(|mut spec| {
                if engines::LOCAL_ONLY.contains(&spec.name.as_str()) {
                    // 覆盖不能删参数：只在本机抓的工具在 Pith 这边去掉付费代取的 via、depth
                    if let Some(props) = spec.params.get_mut("properties").and_then(Value::as_object_mut) {
                        for key in ["via", "depth"] {
                            props.remove(key);
                        }
                    }
                    if let Some(required) = spec.params.get_mut("required").and_then(Value::as_array_mut) {
                        required.retain(|v| !matches!(v.as_str(), Some("via" | "depth")));
                    }
                }
                spec
            })
            .collect();
        Ok(Catalog {
            engine,
            tools,
            overrides: context.overrides,
        })
    }

    fn context(&self, family: Family) -> Context {
        Context {
            app: Some("Pith".into()),
            caller: Some(family.slug().into()),
            ledger: self.ledger.clone(),
            ..Default::default()
        }
    }

    pub(super) fn call(&self, name: &str, args: &Value, ctx: &Ctx<'_>) -> Result<Value, String> {
        let family = ctx.client.family;
        let catalog = self.get(family).ok_or("引擎工具不可用。")?;
        let mut context = self.context(family);
        context.overrides.clone_from(&catalog.overrides);
        let mut options = Options {
            timeout: Some(CALL_TIMEOUT),
            ..Default::default()
        };
        let Some(spec) = catalog.tools.iter().find(|s| s.name == name) else {
            if name == engines::MATHPIX {
                return Err("没有可用的引擎工具 pdf_mathpix，请检查工具开关和报价开关。".into());
            }
            // 开关在校验参数前检查。空值不能通过任何工具的参数校验，重新开了也不会执行。
            return Err(
                match catalog
                    .engine
                    .call(name, &Value::Null, &context, &options)?
                {
                    Called::Failed(e) if e.kind == "disabled" => failed(e),
                    _ => format!("没有可用的引擎工具 {name}。"),
                },
            );
        };
        let local_only = engines::LOCAL_ONLY.contains(&name);
        let paid = matches!(spec.cost, Cost::Metered { .. }) && !local_only;
        let writes = spec.effects.writes != Writes::None;
        let mathpix = name == engines::MATHPIX;
        let mut input = args.clone();
        if local_only {
            // 只在本机抓：via 不是 local 的直接拒，不调引擎；depth 是付费代取用的，拿掉
            if let Some(via) = input.get("via")
                && via != "local"
            {
                return Err("这里只能本机抓（via: local）。".into());
            }
            if let Some(o) = input.as_object_mut() {
                o.remove("depth");
            }
        }
        let studio = ctx.state.studio();
        let cloud = ctx.origin == Origin::Cloud;
        let root = project::roots::real(&studio.root);
        let home = project::home();
        for slot in file_slots(name, &mut input) {
            let raw = slot.as_str().ok_or("文件参数须为路径。")?;
            let inside = cloud || !(Path::new(raw).is_absolute() || raw == "~" || raw.starts_with("~/"));
            let path = file_path(&studio, raw, false)?;
            let path = path.canonicalize().map_err(|_| {
                if cloud {
                    CLOUD_PATH.into()
                } else {
                    format!("找不到文件：{}。", path.display())
                }
            })?;
            check_path(&home, &path, false)?;
            if inside && !path.starts_with(&root) {
                return Err(if cloud { CLOUD_PATH.into() } else { "路径指到了 Studio 外。".into() });
            }
            if !path.is_file() {
                return Err(format!("找不到文件：{}。", path.display()));
            }
            *slot = path.to_string_lossy().into_owned().into();
            context.read.push(path);
        }

        let save_as = if writes || mathpix {
            input
                .as_object_mut()
                .and_then(|o| o.remove(SAVE_AS))
                .map(|value| {
                    let raw = value.as_str().ok_or("save_as 须为路径。")?;
                    let inside = !(Path::new(raw).is_absolute() || raw == "~" || raw.starts_with("~/"));
                    let path = file_path(&studio, raw, !mathpix)?;
                    if mathpix {
                        let dir = path
                            .canonicalize()
                            .ok()
                            .filter(|p| p.is_dir())
                            .ok_or("save_as 的文件夹不存在。")?;
                        if inside && !dir.starts_with(&root) {
                            return Err("路径指到了 Studio 外。".into());
                        }
                        check_save_path(&home, &root, &dir, cloud)?;
                        return Ok(dir);
                    }
                    let filename = path.file_name().ok_or("save_as 要写文件名。")?;
                    let parent = path.parent().ok_or("save_as 要写文件名。")?;
                    let parent = parent
                        .canonicalize()
                        .ok()
                        .filter(|p| p.is_dir())
                        .ok_or("save_as 的上一级文件夹不存在。")?;
                    if inside && !parent.starts_with(&root) {
                        return Err("路径指到了 Studio 外。".into());
                    }
                    if cloud && parent == root {
                        return Err("云端只能存到 Studio 的 Projects、Sources 或 Reports。".into());
                    }
                    let path = parent.join(filename);
                    check_save_path(&home, &root, &path, cloud)?;
                    match fs::symlink_metadata(&path) {
                        Ok(_) => Err("save_as 的文件已存在。".into()),
                        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(path),
                        Err(e) => Err(err(e)),
                    }
                })
                .transpose()?
        } else {
            None
        };
        let target = match save_as {
            Some(path) => Some((path, !mathpix)),
            None if writes || mathpix => {
                let dir = project::roots::real(&studio.projects().join("Pith 引擎"));
                check_save_path(&home, &root, &dir, true)?;
                Some((dir, false))
            }
            None => None,
        };

        let mut estimated = None;
        let mut hold = None;
        if paid {
            let quote = catalog.engine.call(
                engines::MATHPIX_QUOTE,
                &json!({"file": input["file"], "pages": input["pages"]}),
                &context,
                &options,
            )?;
            let data = match quote {
                Called::Done(done) => done.data,
                Called::Failed(e) => return Err(failed(e)),
                Called::Quote { quote, .. } => return Err(ask_owner(quote.map(|q| q.usd))),
            };
            let usd = data["usd"]
                .as_f64()
                .filter(|n| n.is_finite() && *n >= 0.0)
                .ok_or("Mathpix 报价读不了。")?;
            if data["ask"].as_bool().ok_or("Mathpix 报价读不了。")? {
                return Err(ask_owner(Some(usd)));
            }
            hold = Some(gateway::port_meter::Meter::new(&ctx.state.paths.root, agent::budget(ctx.state))
                .reserve(usd, "Mathpix 识别这几页")
                .map_err(|e| e.message)?);
            estimated = Some(usd);
            let key = Secret::for_key(ApiKey::Mathpix, agent::official())
                .load()?
                .ok_or("没填 Mathpix 的密钥（设置 › API 接口）。")?;
            let (id, key) = key.split_once(':').ok_or("Mathpix 的密钥不完整。")?;
            context
                .keys
                .insert("mathpix_app_id".into(), Zeroizing::new(id.trim().into()));
            context
                .keys
                .insert("mathpix_app_key".into(), Zeroizing::new(key.trim().into()));
        }
        // 每次确认的工具只生成新文件。花钱仍须由站主在 Pith 里确认。
        options.yes = !paid && spec.confirm == Confirm::Always;
        let stop = ctx.cancel();
        let _ocr = engines::ocr_turn(name, &input, &|| stop.load(std::sync::atomic::Ordering::Relaxed))?;
        let done = match catalog.engine.call(name, &input, &context, &options)? {
            Called::Done(done) => done,
            Called::Failed(e) => return Err(failed(e)),
            Called::Quote { quote, .. } => {
                return Err(ask_owner(quote.map(|q| q.usd).or(estimated)));
            }
        };
        drop(hold); // 引擎返回前已记账。
        let mut text = done.text.clone();
        if let Some(next) = &done.next {
            text.push_str(&format!(
                "\n\n（没读完：接着读把这些参数加进去再调一次 {name}：{next}）"
            ));
        }
        let mut attachments = Vec::new();
        if let Some((target, exact)) = target.filter(|_| !done.attachments.is_empty()) {
            if exact && done.attachments.len() > 1 {
                return Err("这次交回了多个文件，请省略 save_as。".into());
            }
            if !exact {
                fs::create_dir_all(&target).map_err(err)?;
            }
            for attachment in &done.attachments {
                let path = save_file(
                    name,
                    context.read.first().map(PathBuf::as_path),
                    &target,
                    exact,
                    attachment,
                )?;
                if mathpix {
                    text.push_str(&format!(
                        "\n\n附件 `{}`：`{}`",
                        attachment.filename(),
                        path.display()
                    ));
                } else {
                    text.push_str(&format!("\n\n新文件：`{}`", path.display()));
                }
            }
        }
        if !writes {
            for attachment in &done.attachments {
                let mime = &attachment.mime_type;
                if mime.starts_with("image/") {
                    let data = gateway::images::encode(&fs::read(&attachment.path).map_err(err)?);
                    attachments.push(json!({"type":"image", "data":data, "mimeType":mime}));
                } else if mime.starts_with("text/") {
                    let body = fs::read_to_string(&attachment.path).map_err(err)?;
                    attachments.push(json!({"type":"text", "text":format!("附件 `{}`：\n{body}", attachment.filename())}));
                }
            }
        }
        let mut content = vec![json!({"type":"text", "text":text})];
        content.extend(attachments);
        Ok(json!({"content":content, "structuredContent":done.data, "isError":false}))
    }
}

pub(super) fn listing(spec: &ToolSpec) -> Value {
    let mut params = spec.params.clone();
    let save = save_note(spec);
    if let Some(note) = save {
        params["properties"][SAVE_AS] = json!({"type":"string", "description":note});
    }
    json!({
        "name": spec.name, "title": spec.title, "description": spec.description,
        "inputSchema": params,
        "annotations": {
            "readOnlyHint": save.is_none() && (!matches!(spec.cost, Cost::Metered { .. }) || engines::LOCAL_ONLY.contains(&spec.name.as_str())),
            "openWorldHint": spec.effects.network,
            "destructiveHint": spec.confirm == Confirm::Always,
        }
    })
}

fn save_note(spec: &ToolSpec) -> Option<&'static str> {
    if spec.name == engines::MATHPIX {
        Some(MATHPIX_NOTE)
    } else {
        (spec.effects.writes != Writes::None).then_some(WRITE_NOTE)
    }
}

fn failed(error: ToolError) -> String {
    if error.hint.trim().is_empty() {
        error.message
    } else {
        format!("{}\n{}", error.message, error.hint)
    }
}

fn ask_owner(usd: Option<f64>) -> String {
    let amount = usd.map_or_else(String::new, |usd| format!("约 ${usd:.3}，"));
    format!("这一次{amount}超过花钱的门槛，要站主在 Pith 里自己做。")
}

fn file_slots<'a>(name: &str, input: &'a mut Value) -> Vec<&'a mut Value> {
    if name == "word_readback" {
        // 读回有两份 Word；两条路径都要进引擎的读文件清单。
        return input.as_object_mut().into_iter().flatten()
            .filter_map(|(key, value)| matches!(key.as_str(), "file" | "original").then_some(value))
            .collect();
    }
    engines::file_slots(name, input)
}

fn file_path(studio: &Studio, raw: &str, new_file: bool) -> Result<PathBuf, String> {
    if raw == "~" {
        return Ok(project::home());
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        return Ok(project::home().join(rest));
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    if raw.contains('\0') || !studio.root.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Err("Studio 路径不合规。".into());
    }
    let path = studio.abs(raw).ok_or("Studio 路径不合规。")?;
    let existing = if new_file {
        raw.rsplit_once('/').map(|(dir, _)| dir)
    } else {
        Some(raw)
    };
    if let Some(rel) = existing
        && studio_index::current(studio, rel).map_err(err)?.is_none()
    {
        return Err("找不到 Studio 路径，不能用软链接。".into());
    }
    Ok(path)
}

/// `~/Pith` 谁都不给；`~/Zotero` 只给正式版读、谁都不能往里存；非正式版连正式的 Studio 也不碰（规则 4）。
fn check_path(home: &Path, path: &Path, saving: bool) -> Result<(), String> {
    sealed(agent::official(), home, path, saving)
}

fn sealed(official: bool, home: &Path, path: &Path, saving: bool) -> Result<(), String> {
    let hit = |dir: &str| path.starts_with(project::roots::real(&home.join(dir)));
    if hit("Pith") || ((saving || !official) && hit("Zotero")) || (!official && hit("Documents/Studio")) {
        return Err("不能用受保护的正式数据目录。".into());
    }
    Ok(())
}

fn check_save_path(home: &Path, root: &Path, path: &Path, cloud: bool) -> Result<(), String> {
    check_path(home, path, true)?;
    let Ok(relative) = path.strip_prefix(root) else {
        return if cloud {
            Err(CLOUD_PATH.into())
        } else {
            Ok(())
        };
    };
    let top = relative
        .iter()
        .next()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    let sealed = ["Library", "Chats", "Notes", "Maps", "LLM", "CLI", "Skills"];
    if sealed.iter().any(|name| {
        top.eq_ignore_ascii_case(name) || path.starts_with(project::roots::real(&root.join(name)))
    }) || relative
        .iter()
        .any(|name| name.eq_ignore_ascii_case(".pith"))
    {
        return Err("不能往 Studio 的受保护目录另存。".into());
    }
    if cloud && !["Projects", "Sources", "Reports"].contains(&top) {
        return Err("云端只能存到 Studio 的 Projects、Sources 或 Reports。".into());
    }
    Ok(())
}

fn save_file(
    tool: &str,
    source: Option<&Path>,
    target: &Path,
    exact: bool,
    attachment: &Attachment,
) -> Result<PathBuf, String> {
    let bytes = fs::read(&attachment.path).map_err(err)?;
    let write = |path: &Path| -> io::Result<PathBuf> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
        if let Err(e) = file.write_all(&bytes) {
            let _ = fs::remove_file(path);
            return Err(e);
        }
        Ok(path.to_path_buf())
    };
    if exact {
        return write(target).map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists => "save_as 的文件已存在。".into(),
            _ => format!("新文件存不进去：{e}。"),
        });
    }
    let stem = source
        .unwrap_or(&attachment.path)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy();
    let ext = attachment
        .path
        .extension()
        .map_or_else(String::new, |ext| format!(".{}", ext.to_string_lossy()));
    for n in 1.. {
        let suffix = if n == 1 {
            String::new()
        } else {
            format!(" {n}")
        };
        match write(&target.join(format!("{stem} ({tool}){suffix}{ext}"))) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            other => return other.map_err(err),
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests;
