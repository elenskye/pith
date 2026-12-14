//! XMind 8 的老图（只有 `content.xml`）转成 XMind Zen 的 `content.json`（3.2.0 第 7 期，只导入）。
//!
//! 转得过来的：画布、主题（字、结构、折叠、链接、备注的纯文字、标记、标签、图片、手动位置）、
//! 附着 / 游离 / 概要主题、外框、概要、联系线。转不过来的（样式表、批注、附件、音频）列进「没带过来的」。

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use roxmltree::{Document, Node};
use serde_json::{Map, Value, json};

use super::RESOURCES;

pub struct Converted {
    pub content: String,
    pub missing: Vec<String>,
}

const XMIND: &str = "urn:xmind:xmap:xmlns:content:2.0";
const XLINK: &str = "http://www.w3.org/1999/xlink";
const XHTML: &str = "http://www.w3.org/1999/xhtml";
const SVG: &str = "http://www.w3.org/2000/svg";

fn kids<'a, 'i>(n: Node<'a, 'i>, tag: &'a str) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
    n.children().filter(move |c| c.has_tag_name((XMIND, tag)))
}

fn kid<'a, 'i>(n: Node<'a, 'i>, tag: &'a str) -> Option<Node<'a, 'i>> {
    kids(n, tag).next()
}

fn text_of(n: Node) -> String {
    n.descendants()
        .filter(|d| d.is_text())
        .map(|d| d.text().unwrap_or_default())
        .collect()
}

/// 备注的纯文字：`<plain>` 里的字（老版本有的只有 `<html>`，就取它里面的字，按段换行）
fn note_text(notes: Node) -> Option<String> {
    if let Some(p) = kid(notes, "plain") {
        return Some(text_of(p));
    }
    let html = kid(notes, "html")?;
    let paras: Vec<String> = html
        .descendants()
        .filter(|d| d.has_tag_name((XHTML, "p")))
        .map(text_of)
        .collect();
    Some(if paras.is_empty() {
        text_of(html)
    } else {
        paras.join("\n")
    })
}

struct Ctx<'e> {
    input: &'e Path,
    output: &'e Path,
    images: HashMap<String, String>,
    missing_images: BTreeSet<String>,
    styled: usize,
    attachments: usize,
}

impl Ctx<'_> {
    fn image(&mut self, src: &str) -> Result<Option<String>, String> {
        if let Some(path) = self.images.get(src) {
            return Ok(Some(path.clone()));
        }
        let entry = src.strip_prefix("xap:").filter(|rel| {
            rel.split('/')
                .all(|p| !p.is_empty() && !p.starts_with('.') && !p.contains(['\\', ':']))
        });
        let file = entry
            .and_then(|rel| rel.rsplit('/').next())
            .zip(entry.map(|rel| self.input.join(rel)));
        let Some((file, path)) = file.filter(|(name, path)| {
            name.rsplit_once('.').is_some_and(|(_, ext)| {
                super::IMAGE_EXTS.contains(&ext.to_ascii_lowercase().as_str())
                    || ext.eq_ignore_ascii_case("svg")
            }) && path.is_file()
        }) else {
            self.missing_images.insert(src.to_string());
            return Ok(None);
        };
        let dir = self.output.join(RESOURCES);
        fs::create_dir_all(&dir).map_err(|e| format!("建不了图片文件夹：{e}"))?;
        let mut input = fs::File::open(path).map_err(|e| format!("读不了旧图的图片：{e}"))?;
        let (stem, ext) = file.rsplit_once('.').expect("图片有扩展名");
        let mut name = file.to_string();
        for n in 2.. {
            let occupied = self.images.values().any(|p| {
                p.rsplit('/')
                    .next()
                    .is_some_and(|p| p.to_lowercase() == name.to_lowercase())
            });
            if !occupied {
                match fs::File::create_new(dir.join(&name)) {
                    Ok(mut out) => {
                        std::io::copy(&mut input, &mut out)
                            .map_err(|e| format!("存不了旧图的图片：{e}"))?;
                        let src_path = format!("xap:{RESOURCES}/{name}");
                        self.images.insert(src.to_string(), src_path.clone());
                        return Ok(Some(src_path));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(format!("存不了旧图的图片：{e}")),
                }
            }
            let mut short = String::new();
            let suffix = format!(" {n}.{ext}");
            for c in stem.chars() {
                if short.len() + c.len_utf8() + suffix.len() > 255 {
                    break;
                }
                short.push(c);
            }
            name = short + &suffix;
        }
        unreachable!()
    }

    fn topic(&mut self, n: Node, depth: usize) -> Result<Value, String> {
        if depth > super::MAX_DEPTH {
            return Err("导图主题超过 200 层。".into());
        }
        let mut t = Map::new();
        t.insert("id".into(), json!(n.attribute("id").unwrap_or_default()));
        t.insert("class".into(), json!("topic"));
        t.insert(
            "title".into(),
            json!(kid(n, "title").map(text_of).unwrap_or_default()),
        );
        if let Some(s) = n.attribute("structure-class") {
            t.insert("structureClass".into(), json!(s));
        }
        if n.attribute("branch") == Some("folded") {
            t.insert("branch".into(), json!("folded"));
        }
        if n.attribute("style-id").is_some() {
            self.styled += 1;
        }
        if let Some(href) = n.attribute((XLINK, "href")) {
            if href.starts_with("xap:") {
                self.attachments += 1;
            } else {
                t.insert("href".into(), json!(href));
            }
        }
        if let Some(note) = kid(n, "notes")
            .and_then(note_text)
            .filter(|s| !s.trim().is_empty())
        {
            t.insert("notes".into(), json!({ "plain": { "content": note } }));
        }
        let markers: Vec<Value> = kid(n, "marker-refs")
            .into_iter()
            .flat_map(|m| kids(m, "marker-ref"))
            .filter_map(|m| m.attribute("marker-id"))
            .map(|id| json!({ "markerId": id }))
            .collect();
        if !markers.is_empty() {
            t.insert("markers".into(), Value::Array(markers));
        }
        let labels: Vec<Value> = kid(n, "labels")
            .into_iter()
            .flat_map(|l| kids(l, "label"))
            .map(|l| json!(text_of(l)))
            .collect();
        if !labels.is_empty() {
            t.insert("labels".into(), Value::Array(labels));
        }
        if let Some(img) = n.children().find(|c| c.has_tag_name((XHTML, "img")))
            && let Some(src) = img
                .attribute((XHTML, "src"))
                .or_else(|| img.attribute("src"))
            && let Some(src) = self.image(src)?
        {
            let mut i = Map::new();
            i.insert("src".into(), json!(src));
            for (k, a) in [("width", "width"), ("height", "height")] {
                if let Some(v) = img.attribute((SVG, a)).and_then(|v| v.parse::<f64>().ok()) {
                    i.insert(k.into(), json!(v));
                }
            }
            t.insert("image".into(), Value::Object(i));
        }
        let num = |p: Node, a: &str| p.attribute((SVG, a)).and_then(|v| v.parse::<f64>().ok());
        if let Some(p) = kid(n, "position")
            && let (Some(x), Some(y)) = (num(p, "x"), num(p, "y"))
        {
            t.insert("position".into(), json!({ "x": x, "y": y }));
        }
        let mut children = Map::new();
        for group in kid(n, "children")
            .into_iter()
            .flat_map(|c| kids(c, "topics"))
        {
            let kind = group.attribute("type").unwrap_or("attached");
            let list = kids(group, "topic")
                .map(|c| self.topic(c, depth + 1))
                .collect::<Result<Vec<_>, _>>()?;
            if !list.is_empty() {
                children.insert(kind.into(), Value::Array(list));
            }
        }
        if !children.is_empty() {
            t.insert("children".into(), Value::Object(children));
        }
        let boundaries: Vec<Value> = kid(n, "boundaries")
            .into_iter()
            .flat_map(|b| kids(b, "boundary"))
            .map(|b| {
                let mut o = json!({ "id": b.attribute("id").unwrap_or_default(), "range": b.attribute("range").unwrap_or_default() });
                if let Some(title) = kid(b, "title").map(text_of).filter(|s| !s.is_empty()) {
                    o["title"] = json!(title);
                }
                o
            })
            .collect();
        if !boundaries.is_empty() {
            t.insert("boundaries".into(), Value::Array(boundaries));
        }
        let summaries: Vec<Value> = kid(n, "summaries")
            .into_iter()
            .flat_map(|s| kids(s, "summary"))
            .map(|s| json!({ "id": s.attribute("id").unwrap_or_default(), "range": s.attribute("range").unwrap_or_default(), "topicId": s.attribute("topic-ref").unwrap_or_default() }))
            .collect();
        if !summaries.is_empty() {
            t.insert("summaries".into(), Value::Array(summaries));
        }
        Ok(Value::Object(t))
    }
}

pub fn convert(
    xml: &str,
    input: &Path,
    output: &Path,
    files: &[String],
) -> Result<Converted, String> {
    let doc = Document::parse(xml).map_err(|_| "content.xml 读不了。".to_string())?;
    let mut ctx = Ctx {
        input,
        output,
        images: HashMap::new(),
        missing_images: BTreeSet::new(),
        styled: 0,
        attachments: 0,
    };
    let mut sheets = Vec::new();
    for s in kids(doc.root_element(), "sheet") {
        let Some(root) = kid(s, "topic") else {
            continue;
        };
        let mut sheet = Map::new();
        sheet.insert("id".into(), json!(s.attribute("id").unwrap_or_default()));
        sheet.insert("class".into(), json!("sheet"));
        sheet.insert(
            "title".into(),
            json!(kid(s, "title").map(text_of).unwrap_or_default()),
        );
        sheet.insert("rootTopic".into(), ctx.topic(root, 1)?);
        let rels: Vec<Value> = kid(s, "relationships")
            .into_iter()
            .flat_map(|r| kids(r, "relationship"))
            .map(|r| {
                let mut o = json!({ "id": r.attribute("id").unwrap_or_default(), "end1Id": r.attribute("end1").unwrap_or_default(), "end2Id": r.attribute("end2").unwrap_or_default() });
                if let Some(title) = kid(r, "title").map(text_of).filter(|s| !s.is_empty()) {
                    o["title"] = json!(title);
                }
                o
            })
            .collect();
        if !rels.is_empty() {
            sheet.insert("relationships".into(), Value::Array(rels));
        }
        sheets.push(Value::Object(sheet));
    }
    if sheets.is_empty() {
        return Err("content.xml 里没有画布。".into());
    }
    let mut missing = Vec::new();
    if ctx.styled > 0 || input.join("styles.xml").is_file() {
        missing.push(format!(
            "样式{}",
            if ctx.styled > 0 {
                format!("（{} 个主题）", ctx.styled)
            } else {
                String::new()
            }
        ));
    }
    if ctx.attachments > 0 {
        missing.push(format!("附件 {} 个", ctx.attachments));
    }
    if input.join("comments.xml").is_file() {
        missing.push("批注".into());
    }
    if files
        .iter()
        .any(|name| name.starts_with("audio") || name.ends_with(".amr"))
    {
        missing.push("录音".into());
    }
    if !ctx.missing_images.is_empty() {
        missing.push(format!("图片 {} 张", ctx.missing_images.len()));
    }
    let content = serde_json::to_string(&Value::Array(sheets)).map_err(|e| e.to_string())?;
    Ok(Converted { content, missing })
}
