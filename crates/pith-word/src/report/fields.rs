//! 排出来的 Word 里页眉页脚的域：交出去之前先「算好」，让 Word 打开、原样存一遍不改内容。
//!
//! - 去掉 `w:dirty="true"`：带着它 Word 打开就问「要不要更新域」（是 / 否），站主得点，自动化卡在那里。
//! - `STYLEREF "Title"`（事实调研的页眉是报告标题）结果空着时填上标题：Word 存的时候会把它算出来，
//!   不先填好读回就当成站主加了一段。章名 `STYLEREF 1` 不填：Word 存的时候也留空（真 Word 另存核过）。

use engine_word::Document;

use crate::xml::{escape_text, unescape};

/// 页眉页脚的部件
fn header_or_footer(name: &str) -> bool {
    name.strip_prefix("word/")
        .is_some_and(|rest| (rest.starts_with("header") || rest.starts_with("footer")) && rest.ends_with(".xml") && !rest.contains('/'))
}

/// `STYLEREF "Title"`、`STYLEREF Title`（大小写不论，后面可以带开关）
fn refers_to_title(instruction: &str) -> bool {
    let text = unescape(instruction);
    let mut words = text.split_whitespace();
    words.next().is_some_and(|w| w.eq_ignore_ascii_case("STYLEREF"))
        && words.next().is_some_and(|w| w.trim_matches('"').eq_ignore_ascii_case("Title"))
}

/// 一个部件：去掉 dirty，给空着的标题域填上 `title`
fn settle_part(xml: &str, title: Option<&str>) -> String {
    let mut out = xml.replace(r#" w:dirty="true""#, "").replace(r#" w:dirty="1""#, "");
    let Some(title) = title.map(str::trim).filter(|t| !t.is_empty()) else { return out };
    let mut from = 0;
    while let Some(at) = out[from..].find("<w:instrText").map(|i| i + from) {
        let Some(open_end) = out[at..].find('>').map(|i| i + at + 1) else { break };
        let Some(close) = out[open_end..].find("</w:instrText>").map(|i| i + open_end) else { break };
        from = close;
        if !refers_to_title(&out[open_end..close]) {
            continue;
        }
        let Some(separate) = out[close..].find(r#"w:fldCharType="separate""#).map(|i| i + close) else { continue };
        let Some(end) = out[separate..].find(r#"w:fldCharType="end""#).map(|i| i + separate) else { continue };
        let between = &out[separate..end];
        // 已经有结果、或者里面套着别的域，就不动
        if between.contains("<w:t>") || between.contains("<w:t ") || between.contains(r#"w:fldCharType="begin""#) {
            continue;
        }
        // 结果放在「结束」那一格所在的 run 前面
        let run = ["<w:r>", "<w:r "].iter().filter_map(|tag| out[separate..end].rfind(tag)).max();
        let Some(run) = run.map(|i| i + separate) else { continue };
        let shown = format!(r#"<w:r><w:t xml:space="preserve">{}</w:t></w:r>"#, escape_text(title));
        out.insert_str(run, &shown);
        from = run + shown.len();
    }
    out
}

/// 整份：页眉页脚都过一遍。`title` 是正文里「标题」样式那一段的字（没有就 `None`）
pub fn settle(bytes: &[u8], title: Option<&str>) -> Result<Vec<u8>, String> {
    let err = |e: engine_word::Error| format!("收拾不了页眉页脚的域：{e}");
    let doc = Document::open(bytes).map_err(err)?;
    let mut pkg = doc.package().clone();
    let names: Vec<String> = pkg.names().into_iter().filter(|n| header_or_footer(n)).map(str::to_string).collect();
    let mut changed = false;
    for name in names {
        let xml = pkg.get_str(&name).map_err(err)?;
        let settled = settle_part(&xml, title);
        if settled != xml {
            pkg.set(&name, settled.into_bytes());
            changed = true;
        }
    }
    if !changed {
        return Ok(bytes.to_vec());
    }
    pkg.write().map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIELD: &str = r#"<w:p><w:r><w:fldChar w:fldCharType="begin" w:dirty="true"/></w:r><w:r><w:instrText xml:space="preserve"> STYLEREF &quot;Title&quot; </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#;

    #[test]
    fn title_field_gets_its_result_and_loses_dirty() {
        let out = settle_part(FIELD, Some("调研 & 结论"));
        assert!(!out.contains("dirty"));
        assert!(out.contains(r#"<w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t xml:space="preserve">调研 &amp; 结论</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/>"#), "{out}");
        // 再过一遍不重复填
        assert_eq!(settle_part(&out, Some("调研 & 结论")), out);
    }

    #[test]
    fn other_fields_and_missing_titles_only_lose_dirty() {
        let chapter = FIELD.replace("STYLEREF &quot;Title&quot;", "STYLEREF 1");
        assert_eq!(settle_part(&chapter, Some("标题")), chapter.replace(r#" w:dirty="true""#, ""));
        assert_eq!(settle_part(FIELD, None), FIELD.replace(r#" w:dirty="true""#, ""));
        assert_eq!(settle_part(FIELD, Some("  ")), FIELD.replace(r#" w:dirty="true""#, ""));
        assert!(refers_to_title(r#" STYLEREF Title \* MERGEFORMAT "#));
        assert!(!refers_to_title(" STYLEREF Heading1 "));
    }

    #[test]
    fn only_header_and_footer_parts() {
        assert!(header_or_footer("word/header1.xml") && header_or_footer("word/footer12.xml"));
        assert!(!header_or_footer("word/document.xml") && !header_or_footer("word/_rels/header1.xml.rels"));
    }
}
