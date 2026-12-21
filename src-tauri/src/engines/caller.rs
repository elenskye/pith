//! 引擎调用、确认和输出处理。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use engine_core::call::{ToolError, Zeroizing};
use engine_core::runtime::{Called, Context, Options};
use engine_core::tool::Cost;
use serde_json::{Value, json};

use super::{Catalog, Said, Output, SAVE_AS, MATHPIX_QUOTE, CALL_TIMEOUT, ocr_turn, retry_denied, file_slots, back_to_ids, restore_ids};
use crate::gateway::port_meter::Meter;

/// 编号 → 真路径
pub type Resolve<'a> = Box<dyn Fn(&str) -> Result<PathBuf, String> + Send + Sync + 'a>;

/// 一段对话里调引擎工具要的东西
pub struct Caller<'a> {
    pub catalog: Arc<Catalog>,
    /// 模型写的编号（`PDF-12`、`FILE-3`）→ 真路径（权限在这里查）
    pub resolve: Resolve<'a>,
    /// Mathpix 的 `app_id:app_key`（没填是 None）。只在真要识别时才读（正式版第一次读钥匙串会问）
    pub mathpix: Box<dyn Fn() -> Option<String> + Send + Sync + 'a>,
    /// 月上限（开发版不查）
    pub meter: Option<Meter>,
    /// 页图存在哪（`数据目录/chat-images/`）
    pub images: PathBuf,
    /// 账本、开关和调用日志的底（`ledger_of`）
    pub ledger: Option<String>,
}

impl Caller<'_> {
    /// 调一个工具，交回给模型看的文字和页图。`vision`：这个模型能不能看图
    /// `confirm`：引擎说要先问站主的花钱或危险操作，弹一张「允许 / 不要」的 ASK 卡；`None` 表示无交互（子代理）
    pub fn call(&self, name: &str, input: &Value, vision: bool, cancelled: &(dyn Fn() -> bool + Sync), confirm: Option<&dyn Fn(&crate::harness::AskCard) -> bool>) -> Result<Said, String> {
        self.call_with_file(name, input, vision, cancelled, confirm, None)
    }

    pub(crate) fn call_with_file(&self, name: &str, input: &Value, vision: bool, cancelled: &(dyn Fn() -> bool + Sync), confirm: Option<&dyn Fn(&crate::harness::AskCard) -> bool>, private: Option<(&str, &Path)>) -> Result<Said, String> {
        let Some(tool) = self.catalog.get(name) else {
            return Err(match &self.catalog.problem {
                Some(why) => format!("没有叫 {name} 的工具（{why}）。"),
                None => format!("没有叫 {name} 的工具。"),
            });
        };
        let engine = self.catalog.engine.as_ref().ok_or("没有 engine。")?;
        if !Catalog::offered(tool, vision) {
            return Err(if name == "pdf_render" { "这个模型看不了图，没有 pdf_render。用 pdf_read 读字。".into() } else { format!("这个模型看不了图，没有 {name}。") });
        }
        let mut input = input.clone();
        if name == "ppt_create" && let Some(o) = input.as_object_mut() { o.remove("deck"); }
        let save_as = if tool.writes {
            input
                .as_object_mut()
                .and_then(|o| o.remove(SAVE_AS))
                .and_then(|v| {
                    v.as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                })
        } else {
            None
        };
        if name == "pdf_read"
            && !vision
            && let Some(o) = input.as_object_mut()
        {
            o.insert("images".into(), json!(false));
            o.insert("max_images".into(), json!(0));
        }
        if !vision {
            match name {
                "ppt_pages" => input["show"] = json!(["check"]),
                "ppt_read" => input["images"] = json!(false),
                _ => {}
            }
        }
        // 编号换成真路径，只放行这几个
        let mut files: Vec<(String, PathBuf)> = Vec::new();
        if let Some((reference, path)) = private {
            input.as_object_mut().ok_or("参数须是对象。")?.remove("file");
            files.push((reference.into(), path.to_owned()));
        }
        for id in file_slots(name, &mut input) {
            let Some(s) = id.as_str().map(str::trim).map(str::to_string) else { continue };
            let path = (self.resolve)(&s)?;
            *id = json!(path.to_string_lossy());
            files.push((s, path));
        }
        if let Some((_, path)) = private {
            input["file"] = json!(path.to_string_lossy());
        }
        let mut context = Context {
            app: Some(crate::pdf::app_name().into()),
            caller: Some("pith".into()),
            read: files.iter().map(|(_, p)| p.clone()).collect(),
            ledger: self.ledger.clone(),
            overrides: self.catalog.overrides.clone(),
            ..Default::default()
        };
        let mut yes = false;
        // 每次都要问的（永久涂黑）：先问站主
        if tool.spec.confirm == engine_core::tool::Confirm::Always {
            let Some(ask) = confirm else {
                return Err(format!("{name} 这一步要站主确认，子代理做不了；写进交回的建议，由主模型来问。"));
            };
            let label = files.first().map(|(id, _)| id.as_str()).unwrap_or("文件");
            let card = crate::harness::AskCard::confirm(
                "确认",
                &format!(
                    "{name} 要改 {label}：这一步改了的内容在新文件里救不回来（项目里换掉的原文件能撤销这一回）。"
                ),
                &[("允许", "照这样做"), ("不要", "不做")],
            );
            if !ask(&card) {
                return Err(format!("站主没让做 {name}，没有调。"));
            }
            yes = true;
        }
        let mut hold = None;
        if tool.engine == "pdf" && matches!(tool.spec.cost, Cost::Metered { .. }) {
            let pair = (self.mathpix)().ok_or("没填 Mathpix 的密钥（设置 › API 接口）。扫描页已经在本机识别过了，先用 pdf_read 读字。")?;
            let (id, key) = pair.split_once(':').ok_or("Mathpix 的密钥不完整（设置 › API 接口）。")?;
            context.keys.insert("mathpix_app_id".into(), Zeroizing::new(id.trim().to_string()));
            context.keys.insert("mathpix_app_key".into(), Zeroizing::new(key.trim().to_string()));
            // 先免费报价：查月上限、引擎要不要先问
            let quote = engine.call(MATHPIX_QUOTE, &input, &context, &Options { cancelled: Some(cancelled), timeout: Some(CALL_TIMEOUT), ..Default::default() }).map_err(|e| back_to_ids(&e, &files))?;
            let data = match quote {
                Called::Done(d) => d.data,
                Called::Failed(e) => return Err(said(&e, &files)),
                Called::Quote { .. } => Value::Null,
            };
            let usd = data["usd"].as_f64().unwrap_or(0.0);
            if let Some(m) = &self.meter
                && usd > 0.0
            {
                hold = Some(m.reserve(usd, "Mathpix 识别这几页").map_err(|e| e.message)?);
            }
            if data["ask"].as_bool() == Some(true) {
                let why = data["why"].as_str().unwrap_or("").trim().to_string();
                let pages = data["units"].as_f64().unwrap_or(0.0);
                let label = files.first().map(|(id, _)| id.as_str()).unwrap_or("PDF");
                let Some(ask) = confirm else {
                    return Err(format!("用 Mathpix 识别这 {pages} 页（约 ${usd:.3}）要站主确认，子代理做不了；写进交回的建议，由主模型来问。也可以先用 pdf_read 读本机识别的字，或者一次少识别几页。"));
                };
                if !ask(&crate::harness::AskCard::spend("花钱", &format!("用 Mathpix 识别 {label} 的 {pages} 页，约 ${usd:.3}"), &why)) {
                    return Err(format!("站主没答应这一次（{pages} 页，约 ${usd:.3}），没有调、没花钱。先用 pdf_read 读本机识别的字，或者一次少识别几页。"));
                }
                yes = true;
            }
        }
        // 确认卡回来以后、调引擎以前：附件再过一遍边界（卡出来期间原路径可能被换成指到别处的链接）
        let recheck = || -> Result<(), String> {
            for (id, path) in &files {
                if id.to_ascii_uppercase().starts_with("ATT-") && (self.resolve)(id)? != *path {
                    return Err(format!("{id} 在确认期间变了，没有调。"));
                }
            }
            Ok(())
        };
        if yes {
            recheck()?;
        }
        let _ocr = ocr_turn(name, &input, cancelled)?;
        // 起不来、输出读不懂的错里可能带真路径：也换回编号
        let run = |yes: bool| engine.call(name, &input, &context, &Options { yes, cancelled: Some(cancelled), timeout: Some(CALL_TIMEOUT), ..Default::default() }).map_err(|e| back_to_ids(&e, &files));
        let done = match retry_denied(matches!(tool.spec.cost, Cost::Metered { .. }), || run(yes))? {
            Called::Done(d) => d,
            Called::Failed(e) => return Err(said(&e, &files)),
            Called::Quote { why, .. } => {
                let why = why.unwrap_or_default();
                let Some(ask) = confirm else {
                    return Err(format!("{name} 这一步要站主确认才能花钱（{why}），子代理做不了；写进交回的建议，由主模型来问。"));
                };
                if !ask(&crate::harness::AskCard::spend("花钱", &format!("{name} 这一次要花钱"), &why)) {
                    return Err(format!("这一次要先问站主才能花（{why}），站主没答应，没有调。"));
                }
                recheck()?;
                match run(true)? {
                    Called::Done(d) => d,
                    Called::Failed(e) => return Err(said(&e, &files)),
                    Called::Quote { .. } => return Err("站主答应了，引擎还是要再问一次，没有调。".into()),
                }
            }
        };
        drop(hold); // 引擎返回前已记账。
        let label = files.first().map(|(id, _)| id.clone()).unwrap_or_else(|| "PDF".into());
        let mut text = back_to_ids(&done.text, &files);
        let mut images = Vec::new();
        let mut outputs = Vec::new();
        for a in &done.attachments {
            if tool.writes {
                let bytes =
                    std::fs::read(&a.path).map_err(|e| format!("引擎交回的文件读不了：{e}"))?;
                outputs.push(Output {
                    filename: a.filename().to_string(),
                    mime_type: a.mime_type.clone(),
                    bytes,
                });
                continue;
            }
            match a.mime_type.as_str() {
                m @ ("image/jpeg" | "image/png") if vision => {
                    let bytes = std::fs::read(&a.path).map_err(|e| format!("页图读不了：{e}"))?;
                    let ppt_image = (name == "ppt_pages").then(|| done.data["images"].as_array().into_iter().flatten()
                        .find(|v| v["attachment"].as_str() == Some(a.filename()))).flatten();
                    let page = if ppt_image.is_some_and(|v| v.get("pages").is_some())
                        || (ppt_image.is_none() && name == "ppt_pages" && a.filename().contains("-总览-"))
                    {
                        format!("{label} 总览")
                    } else {
                        ppt_image.and_then(|v| v["page"].as_u64()).and_then(|n| u32::try_from(n).ok())
                            .or_else(|| page_of(name, a.filename())).map(|n| format!("{label} 第 {n} 页")).unwrap_or_else(|| label.clone())
                    };
                    images.push(crate::gateway::images::save(&self.images, bytes, m, &page)?);
                }
                // 一页太长时引擎把全文放在附件里：接在后面给模型
                m if m.starts_with("text/") => {
                    let body = std::fs::read_to_string(&a.path).unwrap_or_default();
                    text.push_str(&format!("\n\n附件 `{}`：\n{}", a.filename(), back_to_ids(&body, &files)));
                }
                _ => {}
            }
        }
        if let Some(next) = &done.next {
            text.push_str(&format!("\n\n（没读完：接着读把这些参数加进去再调一次 {name}：{}）", back_to_ids(&next.to_string(), &files)));
        }
        let mut data = done.data;
        if let Some((reference, _)) = private && input["name"].as_str().is_none_or(|name| name.trim().is_empty())
            && let Some(name) = data["name"].as_str()
        {
            text = text.replace(name, reference);
            data["name"] = json!(reference);
        }
        restore_ids(&mut data, &files);
        let source = input
            .get("file")
            .and_then(Value::as_str)
            .map(PathBuf::from)
            .filter(|_| tool.writes);
        Ok(Said {
            text,
            images,
            artifacts: Vec::new(),
            outputs,
            source,
            save_as,
            data,
            change: None,
        })
    }
}

fn said(e: &ToolError, files: &[(String, PathBuf)]) -> String {
    let s = if e.hint.trim().is_empty() { e.message.clone() } else { format!("{}（{}）", e.message, e.hint) };
    back_to_ids(&s, files)
}

/// 引擎的附件名「page-12.jpg」里的页码
pub(super) fn page_of(tool: &str, filename: &str) -> Option<u32> {
    if tool == "ppt_pages" {
        if filename.contains("-总览-") { return None; }
        return filename.rsplit_once('.')?.0.rsplit_once('-')?.1.parse().ok();
    }
    filename.strip_prefix("page-")?.split(['.', '-']).next()?.parse().ok()
}
