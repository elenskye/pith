//! 与格式无关的文档（`Doc`）和它的 Markdown。概念研究（`concept_engine::render`）、报告（`src-tauri` 的 `report::render`）
//! 先排成 `Doc`，再出 Markdown、HTML；Word 导出在 `src-tauri` 的 `report::word` 里把同一份 `Doc` 换成 engine-word 的中性文档，几种导出的内容一致。

#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text(String),
    Strong(String),
    /// 指向文档里的一处（事实 F3、计算 C1）
    Ref { text: String, target: String },
    Link { text: String, url: String },
    /// 对不上的数：醒目地标出来
    Flag { text: String, why: String },
    /// 小标签（不确定的类型、可信度）
    Tag(String),
}

pub fn text(s: impl Into<String>) -> Inline {
    Inline::Text(s.into())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// 这一行的锚点（F3、S2、C1），别处可以指过来
    pub anchor: Option<String>,
    pub cells: Vec<Vec<Inline>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Para(Vec<Inline>),
    Bullets(Vec<Vec<Inline>>),
    Numbered(Vec<Vec<Inline>>),
    Table { head: Vec<String>, rows: Vec<Row> },
    /// 原文摘录
    Quote(String),
    Sub(String),
    /// 一张图的位置（`id` 是报告里那一块的 id）：Word 里放前端画好的图片、图题写在下面，没交图片的只写图题；
    /// Markdown 写成加粗的图题。数据表另起一块跟在后面
    Figure { id: String, caption: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub title: String,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    pub title: String,
    /// 标题下面的一行说明（时间、模型）
    pub byline: String,
    /// 短答：一直展开
    pub lead: Vec<Block>,
    /// 其余部分：HTML 里折叠，点开才看
    pub sections: Vec<Section>,
}

// ---------- Markdown ----------

fn md_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('|', "\\|").replace('\n', " ").replace('*', "\\*").replace('_', "\\_").replace('`', "\\`").replace('<', "&lt;")
}

fn md_inlines(list: &[Inline]) -> String {
    list.iter()
        .map(|i| match i {
            Inline::Text(t) => md_escape(t),
            Inline::Strong(t) => format!("**{}**", md_escape(t)),
            // 自己指自己的（「依据：F3」）不重复写编号
            Inline::Ref { text, target } if text == target => md_escape(text),
            Inline::Ref { text, target } => format!("**{}**〔{}〕", md_escape(text), target),
            Inline::Link { text, url } => format!("[{}]({})", md_escape(text).replace('[', "\\[").replace(']', "\\]"), url.replace(' ', "%20").replace(')', "%29")),
            Inline::Flag { text, why } => format!("**⚠ {}**（{}）", md_escape(text), md_escape(why)),
            Inline::Tag(t) => format!("〔{}〕", md_escape(t)),
        })
        .collect()
}

fn md_blocks(blocks: &[Block], out: &mut String) {
    for b in blocks {
        match b {
            Block::Para(i) => out.push_str(&format!("{}\n\n", md_inlines(i))),
            Block::Bullets(items) => {
                for i in items {
                    out.push_str(&format!("- {}\n", md_inlines(i)));
                }
                out.push('\n');
            }
            Block::Numbered(items) => {
                for (n, i) in items.iter().enumerate() {
                    out.push_str(&format!("{}. {}\n", n + 1, md_inlines(i)));
                }
                out.push('\n');
            }
            Block::Table { head, rows } => {
                out.push_str(&format!("| {} |\n| {} |\n", head.iter().map(|h| md_escape(h)).collect::<Vec<_>>().join(" | "), head.iter().map(|_| "---").collect::<Vec<_>>().join(" | ")));
                for r in rows {
                    out.push_str(&format!("| {} |\n", r.cells.iter().map(|c| md_inlines(c)).collect::<Vec<_>>().join(" | ")));
                }
                out.push('\n');
            }
            Block::Quote(q) => out.push_str(&format!("> {}\n\n", md_escape(q))),
            Block::Sub(t) => out.push_str(&format!("### {}\n\n", md_escape(t))),
            Block::Figure { caption, .. } => out.push_str(&format!("**{}**\n\n", md_escape(caption))),
        }
    }
}

pub fn markdown(doc: &Doc) -> String {
    let mut out = format!("# {}\n\n{}\n\n## 短答\n\n", md_escape(&doc.title), md_escape(&doc.byline));
    md_blocks(&doc.lead, &mut out);
    for s in &doc.sections {
        out.push_str(&format!("## {}\n\n", md_escape(&s.title)));
        md_blocks(&s.blocks, &mut out);
    }
    out.trim_end().to_string() + "\n"
}

// ---------- HTML ----------

pub fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> Doc {
        Doc {
            title: "示例市 <青年> 失业率 & 工资？".into(),
            byline: "第 1 次调查".into(),
            lead: vec![Block::Numbered(vec![vec![
                text("失业率为 "),
                Inline::Ref { text: "12.3%".into(), target: "F1".into() },
                text("，全国为 "),
                Inline::Flag { text: "17.6%".into(), why: "对不上".into() },
                text(" "),
                Inline::Tag("互相矛盾".into()),
            ]])],
            sections: vec![Section {
                title: "事实表".into(),
                blocks: vec![Block::Table {
                    head: vec!["编号".into(), "来源".into()],
                    rows: vec![Row { anchor: Some("F1".into()), cells: vec![vec![text("F1")], vec![Inline::Link { text: "统计|公报".into(), url: "https://stats.example.invalid/a b".into() }]] }],
                }],
            }],
        }
    }

    #[test]
    fn markdown_has_the_short_answer_first() {
        let md = markdown(&doc());
        assert!(md.starts_with("# 示例市 &lt;青年> 失业率 & 工资？\n\n第 1 次调查\n\n## 短答\n\n1. 失业率为 **12.3%**〔F1〕，全国为 **⚠ 17.6%**（对不上） 〔互相矛盾〕\n"), "{md}");
        assert!(md.contains("## 事实表\n\n| 编号 | 来源 |\n| --- | --- |\n| F1 | [统计\\|公报](https://stats.example.invalid/a%20b) |\n"));
    }
}
