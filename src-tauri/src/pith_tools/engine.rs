//! 各家 Agent 经 MCP 读引擎清单和调用工具。

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use engine_core::call::{Quote, ToolError, Zeroizing};
use engine_core::overrides::{Override, Overrides};
use engine_core::runtime::{Attachment, Called, Context, Engine, Options};
use engine_core::spend::Ledger;
use engine_core::tool::{Confirm, Cost, ToolSpec, Writes};
use serde_json::{Value, json};

use super::connection::{self, Off};
use super::{Ctx, Family, Origin, spec as pith_spec};
use crate::agent::secret::{ApiKey, Secret};
use crate::engines::{self, CALL_TIMEOUT, MAX_IMAGES, MAX_SIDE, SAVE_AS};
use crate::{AppState, Studio, agent, common::err, gateway, project, studio_index};

pub(super) const WRITE_NOTE: &str = "新文件存到 save_as（绝对路径或 Studio 相对路径，不能是已有文件）。不填就存进 Studio/Projects/Pith Engine/。原文件不动。";
pub(super) const MATHPIX_NOTE: &str =
    "识别附件存到 save_as 指定的已有文件夹（绝对路径或 Studio 相对路径）。不填就存进 Studio/Projects/Pith Engine/。";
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
    /// 没给这一家开、站主打得开的
    pub(super) off: Vec<Off>,
    /// 有这件工具、外部各家开不了的（要花钱，或 Pith 有自己的一件）
    closed: Vec<String>,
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
        let engine = Engine::find().ok_or("没装 engine（agent-engine 的 scripts/install.sh）")?;
        let mut context = self.context(family);
        let manifest = engine.manifest(&context)?;
        // 清单里就有版本号，不另起一次 `engine version`
        engines::new_enough(&manifest.version)?;
        let quote_on = manifest.get(engines::MATHPIX_QUOTE).is_some();
        for t in manifest.tools {
            let spec = t.spec;
            let local_only = engines::LOCAL_ONLY.contains(&spec.name.as_str());
            let allowed = if family == Family::Pith {
                engines::pith_mcp_offers(&spec.name, &spec.cost, self.real, quote_on)
                    && spec.effects.writes == Writes::None
            } else {
                engines::external_offers(&spec.name, &spec.cost, self.real, quote_on)
            };
            let mut change = Override::default();
            if allowed {
                let mut description = engines::without_vtt(&spec.name, &spec.description).unwrap_or(spec.description);
                let props = &spec.params["properties"];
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
                if spec.name == "ppt_pages" {
                    change = engines::ppt_pages_override();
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
            .collect::<Vec<_>>();
        let (mut off, mut closed) = (Vec::new(), Vec::new());
        for t in engine.callers(self.ledger.as_deref())?.tools {
            if tools.iter().any(|s| s.name == t.name) {
                continue;
            }
            let offered = if family == Family::Pith {
                t.writes == Writes::None && engines::pith_mcp_offers(&t.name, &t.cost, self.real, quote_on)
            } else {
                engines::external_offers(&t.name, &t.cost, self.real, quote_on)
            };
            if !offered {
                closed.push(t.name);
            } else if t.callers.get(family.slug()).is_some_and(|cell| !cell.on) {
                let paid = matches!(t.cost, Cost::Metered { .. }) && !engines::LOCAL_ONLY.contains(&t.name.as_str());
                off.push(Off { name: t.name, paid, engine: true });
            }
        }
        Ok(Catalog {
            engine,
            tools,
            off,
            closed,
            overrides: context.overrides,
        })
    }

    fn context(&self, family: Family) -> Context {
        Context {
            app: Some(crate::pdf::app_name().into()),
            caller: Some(family.slug().into()),
            ledger: self.ledger.clone(),
            ..Default::default()
        }
    }

    pub(super) fn call(&self, name: &str, args: &Value, ctx: &Ctx<'_>) -> Result<Value, String> {
        let family = ctx.client.family;
        // 引擎没装、读不了时也分得清：`pith_` 开头的不是引擎的
        if name.starts_with("pith_") {
            return Err(connection::unknown(name));
        }
        let catalog = self.get(family).ok_or("引擎工具不可用。")?;
        let mut context = self.context(family);
        context.overrides.clone_from(&catalog.overrides);
        let stop = ctx.cancel();
        let cancelled = || stop.load(std::sync::atomic::Ordering::Relaxed);
        let mut options = Options {
            cancelled: Some(&cancelled),
            timeout: Some(CALL_TIMEOUT),
            ..Default::default()
        };
        let Some(spec) = catalog.tools.iter().find(|s| s.name == name) else {
            return Err(if let Some(off) = catalog.off.iter().find(|o| o.name == name) {
                // 照样交给引擎退一次，它的用量里才记得到。开关在校验参数前检查；空值过不了任何工具的校验，刚重新打开了也不会执行
                catalog.engine.call(name, &Value::Null, &context, &options)?;
                connection::not_enabled(off, &ctx.client, ctx.origin)
            } else if catalog.closed.iter().any(|n| n == name) {
                let own = format!("pith_{name}");
                if name == engines::MATHPIX {
                    "pdf_mathpix 用不了：报价开关（pdf_mathpix_quote）没开，或这是开发版。请站主在 Pith「设置 › 工具 › 引擎工具」里打开报价开关。".into()
                } else if pith_spec(&own).is_some() {
                    format!("引擎工具 {name} 不给外部用，改用 {own}。")
                } else {
                    format!("引擎工具 {name} 要花钱，不给外部用，开关也打不开。要用请站主在 Pith 的对话里做。")
                }
            } else {
                connection::unknown(name)
            });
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
        let mut aliases = Vec::new();
        if name != "ppt_create" && crate::decks::WRITES.contains(&name) && input["file"].as_str().is_none() {
            return Err("文件参数须为路径。".into());
        }
        let mut deck = if name == "ppt_create" {
            input.as_object_mut().and_then(|o| o.remove("deck"))
                .map(|v| v.as_str().map(str::to_string).ok_or("deck 要写稿名。")).transpose()?
        } else { None };
        for (param, slot) in spec.file_args(&mut input) {
            let raw = slot.as_str().ok_or("文件参数须为路径。")?;
            let (path, label) = input_file(&studio, &home, raw, cloud)?;
            if studio.in_decks(&path) {
                if spec.revises.as_deref() == Some(param) && crate::decks::WRITES.contains(&name) {
                    deck = Some(label);
                    continue;
                }
                aliases.push((label, path.clone()));
            }
            *slot = path.to_string_lossy().into_owned().into();
            context.read.push(path);
        }
        if deck.is_some() && input.get(SAVE_AS).is_some() {
            return Err("受控演示草稿不能用 save_as，做完用 pith_deck_publish 交稿。".into());
        }
        if let Some(reference) = deck {
            use crate::decks::{self, Who, draft::Target};
            let target = if name == "ppt_create" {
                Target::Create { deck: &reference, template: args["template"].as_str().unwrap_or("Pith 默认") }
            } else { Target::Edit { file: &reference } };
            let preview = input["check_only"] == true;
            let mut result = None;
            let drafted = crate::net::linked(ctx.cancel(), |cancel| decks::draft::write(
                &ctx.state.paths.root, &studio, Who { client: &ctx.client.name, model: "", merge: &[] },
                target, cancel, preview, |file| {
                    if let Some(path) = file {
                        input["file"] = json!(path);
                        context.read.push(path.to_owned());
                        aliases.push((reference.clone(), path.to_owned()));
                    }
                    let clean = |s: &str| engines::back_to_ids(s, &aliases);
                    let done = match catalog.engine.call(name, &input, &context, &options).map_err(|e| clean(&e))? {
                        Called::Done(done) => done,
                        Called::Failed(e) => return Err(clean(&failed(e))),
                        Called::Quote { .. } => return Err("引擎需要确认。".into()),
                    };
                    let mut text = clean(&done.text);
                    let mut data = done.data;
                    engines::restore_ids(&mut data, &aliases);
                    if file.is_some() && args["name"].as_str().is_none_or(|n| n.trim().is_empty()) {
                        if let Some(n) = data["name"].as_str() { text = text.replace(n, &reference); }
                        data["name"] = json!(reference);
                    }
                    let bytes = if preview || done.attachments.is_empty() { Vec::new() }
                        else if done.attachments.len() == 1 && done.attachments[0].filename().ends_with(".pptx") {
                            fs::read(&done.attachments[0].path).map_err(err)?
                        } else { return Err("引擎须交回一份 .pptx。".into()); };
                    result = Some((text, data));
                    Ok(bytes)
                }));
            let drafted = match drafted {
                Ok(d) => Some(d),
                Err(decks::Rejected::NoOutput) if preview && result.is_some() => None,
                Err(e) => return Err(engines::back_to_ids(&e.to_string(), &aliases)),
            };
            let (mut text, mut data) = result.ok_or("引擎没有结果。")?;
            if let Some(d) = drafted {
                text = text.replace(decks::ENGINE_SAVED, "");
                text.push_str(&format!("\n\n草稿引用：`{}`。接着用最新引用读、改，做完用 pith_deck_publish 交稿。", d.reference));
                for note in d.notices { text.push_str(&format!("\n{note}")); }
                data["draft"] = json!(d.reference);
            }
            return Ok(json!({"content":[{"type":"text","text":text}],"structuredContent":data,"isError":false}));
        }

        // `word_compare` 接着读后面的页时不出文件，原来的 save_as 用不上
        if name == "word_compare" && !input["after"].is_null() && let Some(input) = input.as_object_mut() {
            input.remove(SAVE_AS);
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
                let dir = project::roots::real(&studio.projects().join("Pith Engine"));
                check_save_path(&home, &root, &dir, true)?;
                // 花钱之前先看存不存得了
                if paid {
                    fs::create_dir_all(&dir).map_err(err)?;
                }
                Some((dir, false))
            }
            None => None,
        };

        // 每次确认的工具只生成新文件。花钱仍须由站主在 Pith 里确认。
        options.yes = !paid && spec.confirm == Confirm::Always;
        let called = if paid {
            // 外面只有 Mathpix（`METERED_OUTSIDE`）：别家的密钥从这里拿不到
            if !mathpix {
                return Err(format!("没有可用的引擎工具 {name}。"));
            }
            let key = Secret::for_key(ApiKey::Mathpix, agent::official()).load()?.map(Zeroizing::new);
            engines::give_key(&mut context, ApiKey::Mathpix, key)?;
            let meter = gateway::port_meter::Meter::new(&ctx.state.paths.root, agent::budget(ctx.state));
            engines::Bill {
                engine: &catalog.engine,
                name,
                input: &input,
                context: &context,
                cancelled: &cancelled,
                reserve: &|q: &Quote| meter.reserve(q.usd, "Mathpix 识别这几页").map(Some).map_err(|e| e.message),
                ask: &|quote, _| Err(ask_owner(quote.map(|q| q.usd))),
            }
            .run()
        } else {
            catalog.engine.call(name, &input, &context, &options)
        };
        let done = match called.map_err(|e| engines::back_to_ids(&e, &aliases))? {
            Called::Done(done) => done,
            Called::Failed(e) => {
                let spent = engines::spent_note(&e);
                return Err(engines::back_to_ids(&failed(e), &aliases) + &spent);
            }
            Called::Quote { quote, .. } => return Err(ask_owner(quote.map(|q| q.usd))),
        };
        let mut text = done.text.clone();
        if let Some(next) = &done.next {
            let left = if engines::TRANSCRIBE.contains(&name) { "没转完：接着转" } else { "没读完：接着读" };
            text.push_str(&format!("\n\n（{left}把这些参数加进去再调一次 {name}：{next}）"));
        }
        let mut attachments = Vec::new();
        let mut saved: Vec<String> = Vec::new();
        if let Some((target, exact)) = target.filter(|_| !done.attachments.is_empty()) {
            check_save_path(&home, &root, &project::roots::real(&target), cloud)?;
            if exact && done.attachments.len() > 1 {
                return Err("这次交回了多个文件，请省略 save_as。".into());
            }

            for attachment in &done.attachments {
                // 存到一半失败：这一次已经存下的删掉，不留半套；花过钱的说清楚，别再花一次
                let path = save_file(name, context.read.first().map(PathBuf::as_path), &target, exact, attachment, paid, stop).map_err(|e| {
                    let kept: Vec<&str> = saved.iter().map(String::as_str).filter(|path| fs::remove_file(path).is_err()).collect();
                    let kept = if kept.is_empty() { String::new() } else { format!("已经存下、没能删掉的：{}。", kept.join("、")) };
                    let paid = if paid { "识别已经做完、花过钱了，再调会重新付费。" } else { "" };
                    format!("{e}{kept}{paid}")
                })?;
                saved.push(path.display().to_string());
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
            for attachment in done.attachments.iter().filter(|a| !engines::is_vtt(name, a)) {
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
        let mut data = done.data;
        if engines::TRANSCRIBE.contains(&name) && let Some(data) = data.as_object_mut() {
            data.remove("attachment");
        }
        // 有的客户端（如 Claude Code）只把结构化数据给模型：接着调的参数、存到哪也写进去
        if let Some(next) = &done.next && let Some(data) = data.as_object_mut() && data.get("next") != Some(next) {
            // 有的工具自己的 `next` 只是个游标：另放一份能直接并进参数的
            data.insert(if data.contains_key("next") { "next_args" } else { "next" }.into(), next.clone());
        }
        if !saved.is_empty() && let Some(data) = data.as_object_mut() {
            data.insert("saved".into(), json!(saved));
        }
        let mut result = json!({"content":content, "structuredContent":data, "isError":false});
        engines::restore_ids(&mut result, &aliases);
        Ok(result)
    }
}

pub(super) fn listing(spec: &ToolSpec) -> Value {
    let mut params = spec.params.clone();
    let save = save_note(spec);
    if save.is_some() {
        params["properties"][SAVE_AS] = json!({"type":"string", "description":if spec.name == engines::MATHPIX { "附件另存文件夹" } else { "新文件另存路径" }});
    }
    let mut description = spec.description.clone();
    if crate::decks::WRITES.contains(&spec.name.as_str()) {
        description.push_str(if spec.name == "ppt_create" { " deck 写稿名建草稿，不带 save_as；用 pith_deck_publish 交稿。" } else { " file 写最新 Decks 引用改草稿，不带 save_as。" });
    }
    if spec.name == "ppt_create" {
        params["properties"]["deck"] = json!({"type":"string","description":"Decks 稿名或草稿引用"});
    }
    engine_core::overrides::slim_params(&mut params);
    let reads = save.is_none() && (!matches!(spec.cost, Cost::Metered { .. }) || engines::LOCAL_ONLY.contains(&spec.name.as_str()));
    json!({
        "name": spec.name, "title": spec.title, "description": description,
        "inputSchema": params,
        "annotations": {
            "readOnlyHint": reads,
            "idempotentHint": reads,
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

fn file_path(studio: &Studio, raw: &str, new_file: bool) -> Result<PathBuf, String> {
    if raw == "~" {
        return Ok(project::home());
    }
    let expanded = raw.strip_prefix("~/").map(|rest| project::home().join(rest));
    let path = expanded.as_deref().unwrap_or_else(|| Path::new(raw));
    let given = path.is_absolute().then(|| path.to_path_buf());
    let raw = if path.is_absolute() {
        let Ok(rel) = path.strip_prefix(&studio.root).or_else(|_| path.strip_prefix(project::roots::real(&studio.root))) else {
            return Ok(path.to_path_buf());
        };
        rel.to_str().ok_or("Studio 路径不合规。")?
    } else { raw };
    if raw.contains('\0') || !studio.root.is_dir() {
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
        // 写的是绝对路径：照它自己，云端能不能用由后面按真实位置查
        if let Some(given) = given { return Ok(given); }
        return Err("找不到 Studio 路径，不能用软链接。".into());
    }
    Ok(path)
}

/// 文件引用先过稿件，再按真实路径检查权限。
pub(super) fn input_file(studio: &Studio, home: &Path, raw: &str, cloud: bool) -> Result<(PathBuf, String), String> {
    let raw = raw.trim();
    if Path::new(raw).iter().any(|p| p.eq_ignore_ascii_case(".pith")) { return Err("不能读受保护目录。".into()); }
    if let Some(found) = crate::decks::locate(studio, raw, true) {
        let found = found.map_err(|e| e.to_string())?;
        return Ok((found.path, found.reference));
    }
    let inside = cloud || !(Path::new(raw).is_absolute() || raw == "~" || raw.starts_with("~/"));
    let given = if let Some(rest) = raw.strip_prefix("~/") { home.join(rest) }
        else if Path::new(raw).is_absolute() { PathBuf::from(raw) }
        else { studio.root.join(raw) };
    let given = if given.components().any(|c| c == std::path::Component::ParentDir) { project::roots::real(&given) } else { given };
    if let Some(found) = crate::decks::locate(studio, &given.to_string_lossy(), true) {
        let found = found.map_err(|e| e.to_string())?;
        return Ok((found.path, found.reference));
    }
    let path = file_path(studio, raw, false)?.canonicalize().map_err(|_| "找不到文件。")?;
    check_path(home, &path, false)?;
    if inside && !path.starts_with(project::roots::real(&studio.root)) {
        return Err(if cloud { CLOUD_PATH.into() } else { "路径指到了 Studio 外。".into() });
    }
    if let Some(found) = crate::decks::locate(studio, &path.to_string_lossy(), true) {
        let found = found.map_err(|e| e.to_string())?;
        return Ok((found.path, found.reference));
    }
    if path.iter().any(|p| p.eq_ignore_ascii_case(".pith")) || !path.is_file() {
        return Err("找不到可读文件。".into());
    }
    Ok((path, raw.into()))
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
    Studio::new(root.to_path_buf()).check_decks_write(path)?;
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
    let sealed = ["Library", "Chats", "Notes", "Maps", "LLM", "CLI", "Skills", "Decks"];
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
    // 送检轮次里云端只经 pith_report_write 写记录：多一份 marked.json，核对就成了摆设
    if cloud && top == "Reports" && relative.iter().skip(2).any(|name| name.eq_ignore_ascii_case("rounds")) {
        return Err("云端不能往送检轮次（rounds/）里另存。".into());
    }
    Ok(())
}

fn save_file(
    tool: &str,
    source: Option<&Path>,
    target: &Path,
    exact: bool,
    attachment: &Attachment,
    paid: bool,
    stop: &std::sync::atomic::AtomicBool,
) -> Result<PathBuf, String> {
    // 引擎跑着的时候取消了：花过钱的照存，再调要重新付费
    if !paid && stop.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("已取消。".into());
    }
    // 直接拷，不读进内存：长录音转成的 WAV 能到 1 GB
    let write = |path: &Path| -> io::Result<PathBuf> {
        let mut from = fs::File::open(&attachment.path)?;
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
        if let Err(e) = io::copy(&mut from, &mut file) {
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
    fs::create_dir_all(target).map_err(err)?;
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
