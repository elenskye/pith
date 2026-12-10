//! XML 树用 engine-word 的（没改的标签按原字节写回）。只多一件：引文、模板写进去的字先去掉 XML 1.0 不允许的字符
//! （制表、换行、回车以外的控制字符，U+FFFE、U+FFFF）。字来自 citeproc、Zotero 的 itemData，夹着它们 Word 打不开。
//! agent-engine 1.2.0 起引擎的转义也去（同一个口径），这里再过一遍不改结果，留着是让这条不靠引擎的版本。

use std::borrow::Cow;

pub use engine_word::xml::{El, Node, XmlDoc, parse, unescape};

/// 去掉 XML 1.0 不允许的字符
pub fn clean(v: &str) -> Cow<'_, str> {
    let bad = |c: char| (c < '\u{20}' && !matches!(c, '\t' | '\n' | '\r')) || matches!(c, '\u{FFFE}' | '\u{FFFF}');
    if v.chars().any(bad) { v.chars().filter(|c| !bad(*c)).collect::<String>().into() } else { v.into() }
}

pub fn escape_text(v: &str) -> String {
    engine_word::xml::escape_text(&clean(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_characters_xml_does_not_allow_are_dropped() {
        assert_eq!(escape_text("a\u{1}b\u{8}\u{B}c\td\ne\u{FFFF}<"), "abc\td\ne&lt;");
        assert_eq!(engine_word::xml::escape_attr(&clean("x\u{0}\"y")), "x&quot;y");
        assert_eq!(escape_text("正常的字 & 符号"), "正常的字 &amp; 符号");
        assert!(parse(&format!("<w:t>{}</w:t>", escape_text("坏\u{3}字"))).is_ok());
    }
}
