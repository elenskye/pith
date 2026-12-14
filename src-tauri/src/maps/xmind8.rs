//! XMind 8 的老图（只有 `content.xml`）转成 XMind Zen 的 `content.json`（3.2.0 第 7 期，只导入）。
//!
//! 转得过来的：画布、主题（字、结构、折叠、链接、备注的纯文字、标记、标签、图片、手动位置）、
//! 附着 / 游离 / 概要主题、外框、概要、联系线。转不过来的（样式表、批注、附件、音频）列进「没带过来的」。

use roxmltree::{Document, Node};
use serde_json::{Map, Value, json};

use super::RESOURCES;

pub struct Converted {
    pub content: String,
    /// 挪进 `resources/` 的图（相对路径 → 字节）
    pub images: Vec<(String, Vec<u8>)>,
    pub missing: Vec<String>,
}

const XLINK: &str = "http://www.w3.org/1999/xlink";
const XHTML: &str = "http://www.w3.org/1999/xhtml";
const SVG: &str = "http://www.w3.org/2000/svg";

fn kids<'a, 'i>(n: Node<'a, 'i>, tag: &'a str) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
    n.children()
        .filter(move |c| c.is_element() && c.tag_name().name() == tag)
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
        .filter(|d| d.is_element() && d.tag_name().name() == "p")
        .map(text_of)
        .collect();
    Some(if paras.is_empty() {
        text_of(html)
    } else {
        paras.join("\n")
    })
}

struct Ctx<'e> {
    entries: &'e [(String, Vec<u8>)],
    images: Vec<(String, Vec<u8>)>,
    styled: usize,
    attachments: usize,
}

impl Ctx<'_> {
    /// `xap:attachments/x.png` → 挪进 `resources/x.png`
    fn image(&mut self, src: &str) -> Option<String> {
        let rel = src.strip_prefix("xap:")?;
        let file = rel.rsplit('/').next()?;
        let ext = file.rsplit('.').next()?.to_ascii_lowercase();
        if !(super::IMAGE_EXTS.contains(&ext.as_str()) || ext == "svg") {
            return None;
        }
        let bytes = self.entries.iter().find(|(p, _)| p == rel)?.1.clone();
        let to = format!("{RESOURCES}/{file}");
        if !self.images.iter().any(|(p, _)| *p == to) {
            self.images.push((to.clone(), bytes));
        }
        Some(format!("xap:{to}"))
    }

    fn topic(&mut self, n: Node) -> Value {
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
        if let Some(img) = kid(n, "img")
            && let Some(src) = img.attribute((XHTML, "src")).and_then(|s| self.image(s))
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
            let list: Vec<Value> = kids(group, "topic").map(|c| self.topic(c)).collect();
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
        Value::Object(t)
    }
}

pub fn convert(xml: &str, entries: &[(String, Vec<u8>)]) -> Result<Converted, String> {
    let doc = Document::parse(xml).map_err(|_| "content.xml 读不了。".to_string())?;
    let mut ctx = Ctx {
        entries,
        images: Vec::new(),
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
        sheet.insert("rootTopic".into(), ctx.topic(root));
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
    if ctx.styled > 0 || entries.iter().any(|(p, _)| p == "styles.xml") {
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
    if entries.iter().any(|(p, _)| p == "comments.xml") {
        missing.push("批注".into());
    }
    if entries
        .iter()
        .any(|(p, _)| p.starts_with("audio") || p.ends_with(".amr"))
    {
        missing.push("录音".into());
    }
    let content = serde_json::to_string(&Value::Array(sheets)).map_err(|e| e.to_string())?;
    Ok(Converted {
        content,
        images: ctx.images,
        missing,
    })
}
