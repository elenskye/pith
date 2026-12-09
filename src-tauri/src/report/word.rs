//! 报告、概念研究导出成 Word：同一份 `research_engine::render::Doc` 换成 engine-word 的中性文档，交 `create::docx` 生成
//! （引擎写出前自己读回核对）。和 Markdown、HTML 内容一致。
//!
//! - 标题、署名（副标题）；开头一段一个一级标题（深度调研「短答」，概念研究「概要」）；`rest` 给了就在后面各节前加一个一级标题、
//!   各节用二级，不然各节直接一级。
//! - 行内：`Strong` 加粗；`Ref` 是加粗的文档内跳转（指到表格那一行的书签，指不到的只加粗）；`Flag` 红字黄底加粗、后面小一号写原因；
//!   `Tag` 写成「〔标签〕」，深黄。
//! - 图：`Figure` 交了 PNG（前端用报告页同一个函数画的 SVG 转的）就是一张居中的图、图题写在下面；没交（命令行、测试）只写图题
//!   （三级标题，和以前一样）。数据表是下一块，照旧跟在图下面。
//! - 样子用引擎的「素净」（宋体 / Times New Roman 五号，标题黑体 / Arial，细线表格），页边距和以前一样。

use std::collections::{BTreeMap, BTreeSet};

use engine_word::create::{self, Options};
use engine_word::neutral::{Block, Doc, Inline, ListItem, Look, Margins, Meta, Page, Row};
use research_engine::render as rr;

/// 一张画好的图：PNG 字节和在纸上的大小（磅）
#[derive(Clone, Debug)]
pub struct Picture {
    pub png: Vec<u8>,
    pub width_pt: f64,
    pub height_pt: f64,
}

/// 书签名加前缀，免得和 Word 自己的（`_Toc…`）撞上
fn mark(anchor: &str) -> String {
    format!("r_{anchor}")
}

fn colored(s: String, bold: bool, color: &str, highlight: Option<&str>) -> Inline {
    let mut i = Inline::text(s);
    if let Inline::Text { bold: b, color: c, highlight: h, .. } = &mut i {
        *b = bold;
        *c = Some(color.into());
        *h = highlight.map(str::to_string);
    }
    i
}

struct Conv<'a> {
    anchors: BTreeSet<String>,
    pictures: &'a BTreeMap<String, Picture>,
    media: BTreeMap<String, Vec<u8>>,
}

impl Conv<'_> {
    fn inlines(&self, list: &[rr::Inline]) -> Vec<Inline> {
        let mut out = Vec::new();
        for i in list {
            match i {
                rr::Inline::Text(t) => out.push(Inline::text(t.clone())),
                rr::Inline::Strong(t) => out.push(Inline::bold(t.clone())),
                rr::Inline::Ref { text, target } if self.anchors.contains(target) => out.push(Inline::Ref { to: mark(target), inlines: vec![Inline::bold(text.clone())] }),
                rr::Inline::Ref { text, .. } => out.push(Inline::bold(text.clone())),
                rr::Inline::Link { text, url } if url.starts_with("http://") || url.starts_with("https://") => out.push(Inline::Link { url: url.clone(), inlines: vec![Inline::text(text.clone())] }),
                rr::Inline::Link { text, .. } => out.push(Inline::text(text.clone())),
                rr::Inline::Flag { text, why } => {
                    out.push(colored(text.clone(), true, "#C00000", Some("yellow")));
                    out.push(colored(format!("（{why}）"), false, "#C00000", None));
                }
                rr::Inline::Tag(t) => out.push(colored(format!("〔{t}〕"), false, "#7F6000", None)),
            }
        }
        out
    }

    fn list(&self, ordered: bool, items: &[Vec<rr::Inline>]) -> Block {
        Block::List { ordered, start: None, items: items.iter().map(|i| ListItem { level: 0, inlines: self.inlines(i), ordered: None, done: None }).collect() }
    }

    fn blocks(&mut self, list: &[rr::Block], out: &mut Vec<Block>) {
        for b in list {
            out.push(match b {
                rr::Block::Para(i) => Block::Para { inlines: self.inlines(i), align: None, bookmark: None },
                rr::Block::Sub(t) => heading(3, t),
                rr::Block::Quote(q) => Block::Quote { inlines: vec![Inline::text(q.clone())], label: None, tint: None },
                rr::Block::Bullets(items) => self.list(false, items),
                rr::Block::Numbered(items) => self.list(true, items),
                rr::Block::Table { head, rows } => Block::Table {
                    head: Some(head.iter().map(|h| vec![Inline::text(h.clone())]).collect()),
                    rows: rows.iter().map(|r| Row { cells: r.cells.iter().map(|c| self.inlines(c)).collect(), bookmark: r.anchor.as_deref().map(mark) }).collect(),
                },
                rr::Block::Figure { id, caption } => match self.pictures.get(id) {
                    Some(p) => {
                        let src = format!("figure-{}.png", self.media.len() + 1);
                        self.media.insert(src.clone(), p.png.clone());
                        Block::Picture { src, width_pt: p.width_pt, height_pt: p.height_pt, caption: Some(caption.clone()), alt: Some(caption.clone()) }
                    }
                    None => heading(3, caption),
                },
            });
        }
    }
}

fn heading(level: u8, s: &str) -> Block {
    Block::Heading { level, inlines: vec![Inline::text(s)], bookmark: None }
}

fn anchors_in(list: &[rr::Block], out: &mut BTreeSet<String>) {
    for b in list {
        if let rr::Block::Table { rows, .. } = b {
            out.extend(rows.iter().filter_map(|r| r.anchor.clone()));
        }
    }
}

/// 报告 → .docx 的字节。`lead` 是开头一段的一级标题，`rest` 给了就在后面各节前加一个一级标题；
/// `pictures` 按图那一块的 id 给画好的图（没有的只写图题）
pub fn docx(doc: &rr::Doc, lead: &str, rest: Option<&str>, pictures: &BTreeMap<String, Picture>) -> Result<Vec<u8>, String> {
    let mut anchors = BTreeSet::new();
    anchors_in(&doc.lead, &mut anchors);
    for s in &doc.sections {
        anchors_in(&s.blocks, &mut anchors);
    }
    let mut c = Conv { anchors, pictures, media: BTreeMap::new() };
    let mut blocks = vec![heading(1, lead)];
    c.blocks(&doc.lead, &mut blocks);
    if let Some(r) = rest {
        blocks.push(heading(1, r));
    }
    for s in &doc.sections {
        blocks.push(heading(if rest.is_some() { 2 } else { 1 }, &s.title));
        c.blocks(&s.blocks, &mut blocks);
    }
    let out = Doc {
        title: doc.title.clone(),
        meta: Meta { subtitle: Some(doc.byline.clone()).filter(|x| !x.trim().is_empty()), author: Some("Pith".into()), ..Meta::default() },
        blocks,
        // 页边距照以前：上下 2.54 厘米、左右 2.12 厘米
        look: Look { page: Page { margins_cm: Margins { top: 2.54, right: 2.12, bottom: 2.54, left: 2.12 }, ..Page::default() }, ..Look::default() },
    };
    let made = create::docx(&out, &Options { media: c.media, template: None }).map_err(|e| format!("写不出 Word 文档：{e}"))?;
    Ok(made.bytes)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use engine_word::document::Document;
    use research_engine::render::{Row as RRow, Section, text};

    /// 一张真的 1×1 PNG
    pub fn tiny_png() -> Vec<u8> {
        crate::web::claude::base64_decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==").unwrap()
    }

    fn sample() -> rr::Doc {
        rr::Doc {
            title: "示例市 <青年> 就业 & 工资".into(),
            byline: "第 1 次调查".into(),
            lead: vec![
                rr::Block::Numbered(vec![vec![text("失业率为 "), rr::Inline::Ref { text: "12.3%".into(), target: "F1".into() }, text("，"), rr::Inline::Flag { text: "17.6%".into(), why: "对不上".into() }, rr::Inline::Tag("互相矛盾".into()), rr::Inline::Ref { text: "F9".into(), target: "F9".into() }]]),
                rr::Block::Sub("没有查到的".into()),
                rr::Block::Bullets(vec![vec![text("灵活就业")]]),
                rr::Block::Figure { id: "b3".into(), caption: "图 1：失业率（单位：%）".into() },
                rr::Block::Table { head: vec![String::new(), "失业率".into()], rows: vec![RRow { anchor: None, cells: vec![vec![text("2023")], vec![text("21.3 [1]")]] }] },
                rr::Block::Figure { id: "b9".into(), caption: "图 2：没画的".into() },
            ],
            sections: vec![Section {
                title: "事实表".into(),
                blocks: vec![rr::Block::Table {
                    head: vec!["编号".into(), "来源".into(), "摘录".into()],
                    rows: vec![RRow { anchor: Some("F1".into()), cells: vec![vec![text("F1")], vec![rr::Inline::Link { text: "公报".into(), url: "https://stats.example.invalid/a?x=1&y=2".into() }], vec![text("2024\t12.3")]] }],
                }],
            }],
        }
    }

    fn pictures() -> BTreeMap<String, Picture> {
        BTreeMap::from([("b3".to_string(), Picture { png: tiny_png(), width_pt: 480.0, height_pt: 240.0 })])
    }

    #[test]
    fn report_becomes_a_word_document_with_pictures() {
        let bytes = docx(&sample(), "短答", Some("全过程"), &pictures()).unwrap();
        let doc = Document::open(&bytes).unwrap();
        let text = doc.text().unwrap();
        for part in ["示例市 <青年> 就业 & 工资", "第 1 次调查", "短答", "失业率为 12.3%，17.6%（对不上）〔互相矛盾〕F9", "没有查到的", "图 1：失业率（单位：%）", "图 2：没画的", "全过程", "事实表", "灵活就业"] {
            assert!(text.contains(part), "缺「{part}」：\n{text}");
        }
        let o = doc.outline().unwrap();
        let heads: Vec<(u8, String)> = o.paragraphs.iter().filter_map(|p| p.outline_level.map(|l| (l, p.text.clone()))).collect();
        assert_eq!(heads, [(1, "短答".to_string()), (3, "没有查到的".into()), (3, "图 2：没画的".into()), (1, "全过程".into()), (2, "事实表".into())]);
        assert_eq!((o.tables, o.figures), (2, 1));
        // 一张图（嵌进去的 PNG），图题紧跟在下面，再下面是数据表
        let at = o.paragraphs.iter().position(|p| p.figure).unwrap();
        assert_eq!(o.paragraphs[at + 1].text, "图 1：失业率（单位：%）");
        assert!(o.paragraphs[at + 2].in_table);
        let pkg = doc.package();
        let main = pkg.get_str("word/document.xml").unwrap();
        assert_eq!(main.matches("<w:drawing>").count(), 1);
        assert!(main.contains(r#"descr="图 1：失业率（单位：%）""#));
        // 数字点回事实表那一行；指不到的只加粗、不留断的跳转
        assert!(main.contains(r#"w:anchor="r_F1""#) && main.contains(r#"w:name="r_F1""#) && !main.contains("r_F9"));
        let media = pkg.names().into_iter().find(|n| n.starts_with("word/media/") && n.ends_with(".png")).unwrap();
        assert_eq!(pkg.get(media).unwrap(), tiny_png().as_slice(), "PNG 原样放进去");
    }

    /// 概念研究用自己的标题：「概要」，各节直接是一级标题
    #[test]
    fn concept_headings() {
        let bytes = docx(&sample(), "概要", None, &BTreeMap::new()).unwrap();
        let doc = Document::open(&bytes).unwrap();
        let o = doc.outline().unwrap();
        let heads: Vec<(u8, String)> = o.paragraphs.iter().filter_map(|p| p.outline_level.map(|l| (l, p.text.clone()))).collect();
        assert!(heads.contains(&(1, "概要".to_string())) && heads.contains(&(1, "事实表".to_string())) && !heads.iter().any(|h| h.0 == 2), "{heads:?}");
        assert_eq!(o.figures, 0);
    }
}
