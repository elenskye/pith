//! 文字的「折叠」：只容忍空白和全半角的差异（v0.3 `decisions/0020`「核对」；概念研究的 `concept_engine::fold` 在它上面再放宽）。
//!
//! 折叠 = 去掉所有空白 + 全角形式（Ｕ+FF01–FF5E、全角空格）换成半角。别的一概不动：
//! 「。」和「.」、弯引号和直引号、简体和繁体都算不同的字。

/// 一个字符折叠后是什么；空白返回 `None`（被去掉）
pub fn fold_char(c: char) -> Option<char> {
    if c.is_whitespace() || matches!(c, '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' | '\u{00AD}') {
        return None;
    }
    Some(half_width(c))
}

/// 全角形式换成半角（不去空白）
pub fn half_width(c: char) -> char {
    match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        '\u{3000}' => ' ',
        _ => c,
    }
}

pub fn fold(text: &str) -> String {
    text.chars().filter_map(fold_char).collect()
}

/// 在原文里的位置，按字符数，`start..end`
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

/// 按字符位置切原文
pub fn slice_chars(text: &str, start: usize, end: usize) -> String {
    text.chars().skip(start).take(end.saturating_sub(start)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_only_whitespace_and_width() {
        assert_eq!(fold("示例市 ２０２４ 年\n青年失业率为　１２．３％"), "示例市2024年青年失业率为12.3%");
        assert_eq!(fold("A，B；C（D）"), "A,B;C(D)");
        // 不是全半角关系的不动
        assert_eq!(fold("句号。和.不同"), "句号。和.不同");
        assert_eq!(fold("“弯”和\"直\""), "“弯”和\"直\"");
        assert_eq!(fold("零宽\u{200B}空格"), "零宽空格");
    }

}
