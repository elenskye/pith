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
use crate::{AppState, Studio, agent, common::err, gateway, project};

const WRITE_NOTE: &str = "新文件存到 save_as（绝对路径，不能是已有文件）。不填就存进 Studio/Projects/Pith 引擎/。原文件不动。";
const CLOUD_PATH: &str = "云端只能用 Studio 里的文件。";

pub(crate) struct Catalogs {
    real: bool,
    ledger: Option<String>,
    switches: Option<PathBuf>,
    cache: Mutex<Cache>,
}

#[derive(Default)]
struct Cache {
    modified: Option<SystemTime>,
    families: BTreeMap<&'static str, Option<Arc<Catalog>>>,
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
        let modified = self
            .switches
            .as_ref()
            .and_then(|p| fs::metadata(p).ok()?.modified().ok());
        if cache.modified != modified {
            cache.modified = modified;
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
        for t in manifest.tools {
            let spec = t.spec;
            let allowed = if family == Family::Pith {
                engines::app_allows(&spec.name, &spec.cost, self.real)
            } else {
                engines::can_bill(&spec.name, &spec.cost, self.real)
            };
            let mut change = Override::default();
            if allowed {
                let mut description = spec.description;
                let props = &spec.params["properties"];
                if engines::file_fields(&spec.name)
                    .iter()
                    .any(|key| props.get(key).is_some())
                {
                    description.push_str(" 文件参数本机写绝对路径，云端只认 Studio 里的文件。");
                }
                if spec.effects.writes != Writes::None {
                    description.push(' ');
                    description.push_str(WRITE_NOTE);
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
        let paid = matches!(spec.cost, Cost::Metered { .. });
        let writes = spec.effects.writes != Writes::None;
        let mut input = args.clone();
        let studio = ctx.state.studio();
        let cloud = (ctx.origin == Origin::Cloud)
            .then(|| {
                studio
                    .root
                    .canonicalize()
                    .map_err(|_| CLOUD_PATH.to_string())
            })
            .transpose()?;
        for slot in engines::file_slots(name, &mut input) {
            let path = absolute(slot.as_str().ok_or("文件参数要写绝对路径。")?)?;
            let path = match &cloud {
                Some(root) => in_studio(&path, root)?,
                None => path,
            };
            if !path.is_file() {
                return Err(format!("找不到文件：{}。", path.display()));
            }
            *slot = path.to_string_lossy().into_owned().into();
            context.read.push(path);
        }

        let save_as = if writes {
            input
                .as_object_mut()
                .and_then(|o| o.remove(SAVE_AS))
                .map(|value| {
                    let path = absolute(value.as_str().ok_or("save_as 要写绝对路径。")?)?;
                    let filename = path.file_name().ok_or("save_as 要写文件名。")?;
                    let parent = path.parent().ok_or("save_as 要写文件名。")?;
                    let parent = match &cloud {
                        Some(root) => in_studio(parent, root)?,
                        None => parent.to_path_buf(),
                    };
                    if !parent.is_dir() {
                        return Err("save_as 的上一级文件夹不存在。".into());
                    }
                    let path = parent.join(filename);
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

        let mut estimated = None;
        if paid {
            let quote = catalog
                .engine
                .call("pdf_mathpix_quote", &input, &context, &options)?;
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
            gateway::port_meter::Meter::new(&ctx.state.paths.root, agent::budget(ctx.state))
                .check(usd, "Mathpix 识别这几页")
                .map_err(|e| e.message)?;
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
        let done = match catalog.engine.call(name, &input, &context, &options)? {
            Called::Done(done) => done,
            Called::Failed(e) => return Err(failed(e)),
            Called::Quote { quote, .. } => {
                return Err(ask_owner(quote.map(|q| q.usd).or(estimated)));
            }
        };
        let mut text = done.text.clone();
        if let Some(next) = &done.next {
            text.push_str(&format!(
                "\n\n（没读完：接着读把这些参数加进去再调一次 {name}：{next}）"
            ));
        }
        let mut attachments = Vec::new();
        if writes && !done.attachments.is_empty() {
            if save_as.is_some() && done.attachments.len() > 1 {
                return Err("这次交回了多个文件，请省略 save_as。".into());
            }
            for attachment in &done.attachments {
                let path = save_file(
                    &studio,
                    name,
                    context.read.first().map(PathBuf::as_path),
                    save_as.as_deref(),
                    attachment,
                )?;
                text.push_str(&format!("\n\n新文件：`{}`", path.display()));
            }
        } else {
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
    let writes = spec.effects.writes != Writes::None;
    let mut params = spec.params.clone();
    if writes {
        params["properties"][SAVE_AS] = json!({"type":"string", "description":WRITE_NOTE});
    }
    json!({
        "name": spec.name, "title": spec.title, "description": spec.description,
        "inputSchema": params,
        "annotations": {
            "readOnlyHint": !writes && !matches!(spec.cost, Cost::Metered { .. }),
            "openWorldHint": spec.effects.network,
            "destructiveHint": spec.confirm == Confirm::Always,
        }
    })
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

fn absolute(raw: &str) -> Result<PathBuf, String> {
    let path = match raw {
        "~" => project::home(),
        _ => raw
            .strip_prefix("~/")
            .map_or_else(|| PathBuf::from(raw), |rest| project::home().join(rest)),
    };
    if path.is_absolute() {
        Ok(path)
    } else {
        Err("文件参数要写绝对路径。".into())
    }
}

fn in_studio(path: &Path, root: &Path) -> Result<PathBuf, String> {
    path.canonicalize()
        .ok()
        .filter(|p| p.starts_with(root))
        .ok_or_else(|| CLOUD_PATH.into())
}

fn save_file(
    studio: &Studio,
    tool: &str,
    source: Option<&Path>,
    save_as: Option<&Path>,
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
    if let Some(path) = save_as {
        return write(path).map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists => "save_as 的文件已存在。".into(),
            _ => format!("新文件存不进去：{e}。"),
        });
    }
    let root = studio.root.canonicalize().map_err(err)?;
    let dir = studio.projects().join("Pith 引擎");
    if !project::roots::real(&dir).starts_with(&root) {
        return Err("新文件要存进 Studio。".into());
    }
    fs::create_dir_all(&dir).map_err(err)?;
    let dir = in_studio(&dir, &root)?;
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
        match write(&dir.join(format!("{stem} ({tool}){suffix}{ext}"))) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            other => return other.map_err(err),
        }
    }
    unreachable!()
}
