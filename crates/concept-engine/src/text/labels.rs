//! 单元名称、序号和目录项种类的识别。

use super::is_cjk;

pub fn roman(n: u32) -> String {
    let table = [(1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"), (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")];
    let mut n = n;
    let mut out = String::new();
    for (v, s) in table {
        while n >= v {
            out.push_str(s);
            n -= v;
        }
    }
    out
}

pub(super) fn parse_roman(s: &str) -> Option<u32> {
    let s = s.to_ascii_uppercase();
    if s.is_empty() || !s.chars().all(|c| "IVXLCDM".contains(c)) {
        return None;
    }
    let val = |c| match c {
        'I' => 1,
        'V' => 5,
        'X' => 10,
        'L' => 50,
        'C' => 100,
        'D' => 500,
        _ => 1000,
    };
    let chars: Vec<u32> = s.chars().map(val).collect();
    let mut total = 0i64;
    for (i, v) in chars.iter().enumerate() {
        if chars.get(i + 1).is_some_and(|n| n > v) {
            total -= *v as i64;
        } else {
            total += *v as i64;
        }
    }
    (total > 0 && roman(total as u32) == s).then_some(total as u32)
}

pub(super) fn parse_english_number(s: &str) -> Option<u32> {
    const ONES: [&str; 20] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen"];
    const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    let s = s.to_ascii_lowercase();
    if let Some(i) = ONES.iter().position(|w| *w == s) {
        return Some(i as u32);
    }
    let (t, o) = s.split_once('-').unwrap_or((&s, ""));
    let ti = TENS.iter().position(|w| !w.is_empty() && *w == t)? as u32;
    let oi = if o.is_empty() { 0 } else { ONES.iter().position(|w| *w == o).filter(|i| *i < 10)? as u32 };
    Some(ti * 10 + oi)
}

pub fn parse_chinese_number(s: &str) -> Option<u32> {
    if s.chars().all(|c| c.is_ascii_digit()) {
        return s.parse().ok();
    }
    let digit = |c| match c {
        '零' | '〇' => Some(0),
        '一' => Some(1),
        '二' | '两' => Some(2),
        '三' => Some(3),
        '四' => Some(4),
        '五' => Some(5),
        '六' => Some(6),
        '七' => Some(7),
        '八' => Some(8),
        '九' => Some(9),
        _ => None,
    };
    let mut total = 0;
    let mut cur = 0;
    let mut any = false;
    for c in s.chars() {
        any = true;
        match c {
            '十' => {
                total += if cur == 0 { 10 } else { cur * 10 };
                cur = 0;
            }
            '百' => {
                total += if cur == 0 { 100 } else { cur * 100 };
                cur = 0;
            }
            c => cur = cur * 10 + digit(c)?,
        }
    }
    any.then_some(total + cur)
}

fn ordinal_word(w: &str) -> Option<u32> {
    let w = w.trim_end_matches(['.', ':', ',']);
    w.parse().ok().or_else(|| parse_roman(w)).or_else(|| parse_english_number(w))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Label {
    Book(Option<u32>),
    Chapter(Option<u32>),
    Section,
    Guide,
    Notes,
    Matter,
    Other,
}

const MATTER_WORDS: &[&str] = &[
    "contents", "table of contents", "copyright", "title page", "titlepage", "cover", "index", "indexs", "preface", "foreword", "acknowledg", "abbreviation", "key dates", "chronology", "bibliography", "further reading", "glossary", "dedication", "epigraph", "colophon", "about the", "a note on", "list of", "目录", "目次", "版权", "书名页", "扉页", "封面", "索引", "前言", "序言", "总序", "丛书", "致谢", "缩略", "年表", "参考文献", "书目", "术语表", "关于译者", "关于作者", "译后记", "后记", "出版说明",
];
const NOTES_WORDS: &[&str] = &["footnotes", "endnotes", "notes", "注释", "尾注", "脚注"];
const GUIDE_WORDS: &[&str] = &["导读", "导言", "导论", "解读", "analytical introduction", "editor's introduction", "editor’s introduction", "translator's introduction", "translator’s introduction", "introduction by", "commentary"];

pub(super) fn classify(label: &str) -> Label {
    let t = label.trim();
    let lower = t.to_lowercase();
    let has = |list: &[&str]| list.iter().any(|w| lower.contains(w));
    // 导读先认：「〔第四章导读〕」不是第四章
    if has(GUIDE_WORDS) {
        return Label::Guide;
    }
    let words: Vec<&str> = lower.split_whitespace().collect();
    if let [first, second, ..] = words.as_slice() {
        if matches!(*first, "book" | "livre" | "volume") {
            return Label::Book(ordinal_word(second));
        }
        if *first == "chapter" || *first == "chap." {
            return Label::Chapter(ordinal_word(second));
        }
        if matches!(*first, "part" | "section" | "sect.") {
            return Label::Section;
        }
    }
    // 第一编、第一篇、第三章、第一部分、第二节
    let cleaned: String = t.chars().filter(|c| !c.is_whitespace() && *c != '\u{3000}').collect();
    let cleaned = cleaned.trim_start_matches(['〔', '［', '【', '(', '（']);
    if let Some(rest) = cleaned.strip_prefix('第') {
        let num: String = rest.chars().take_while(|c| "零〇一二两三四五六七八九十百0123456789".contains(*c)).collect();
        let after: String = rest.chars().skip(num.chars().count()).collect();
        if !num.is_empty() {
            let n = parse_chinese_number(&num);
            if after.starts_with('编') || after.starts_with('篇') || after.starts_with('卷') {
                return Label::Book(n);
            }
            if after.starts_with('章') {
                return Label::Chapter(n);
            }
            if after.starts_with("部分") || after.starts_with('节') {
                return Label::Section;
            }
        }
    }
    if has(NOTES_WORDS) && !lower.contains("plan") {
        return Label::Notes;
    }
    if has(MATTER_WORDS) {
        return Label::Matter;
    }
    Label::Other
}

pub(super) fn intro_like(label: &str) -> bool {
    let l = label.to_lowercase();
    l.contains("introduction") || l.contains("引言") || l.contains("引 言")
}

/// 只留字母和数字，小写（比单元名和书名用）
fn letters(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// 去掉括号里的字
fn without_brackets(s: &str) -> String {
    let mut depth = 0u32;
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '(' | '（' | '[' | '［' => depth += 1,
            ')' | '）' | ']' | '］' => depth = depth.saturating_sub(1),
            c if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// 单元名就是书名（「《国富论》」「《国富论》（上）」「The Wealth of Nations Books I-III」）：书名页、分册的封面
pub(super) fn title_like(label: &str, title: &str) -> bool {
    let l = letters(&without_brackets(label));
    if l.is_empty() {
        return false;
    }
    title.split([':', '：', '(', '（', ')', '）', '—', '–', '|', '·']).map(letters).any(|seg| {
        let long_enough = seg.chars().count() >= if seg.chars().any(is_cjk) { 2 } else { 6 };
        long_enough && (l == seg || l.starts_with(&seg))
    })
}

/// 注释的小目录：「Page 128」「p. 60」「第 128 页」
pub(super) fn page_like(label: &str) -> bool {
    let l = label.trim().to_lowercase();
    let number = |s: &str| !s.is_empty() && (s.chars().all(|c| c.is_ascii_digit()) || parse_roman(s).is_some());
    if let Some(rest) = l.strip_prefix("pages").or_else(|| l.strip_prefix("page")).or_else(|| l.strip_prefix("pp.")).or_else(|| l.strip_prefix("p.")) {
        return number(rest.trim().trim_end_matches('.'));
    }
    let cleaned: String = l.chars().filter(|c| !c.is_whitespace()).collect();
    cleaned.strip_prefix('第').and_then(|r| r.strip_suffix('页')).is_some_and(|n| parse_chinese_number(n).is_some())
}

/// 光写着「Introduction」（斯密自己的是「Introduction and Plan of the Work」）
pub(super) fn bare_introduction(label: &str) -> bool {
    matches!(letters(label).as_str(), "introduction" | "theintroduction")
}

pub(super) fn ends_sentence(text: &str) -> bool {
    text.trim_end().chars().last().is_some_and(|c| ".。!！?？;；:：,，”’\"'）)".contains(c))
}

/// 去掉括号、空白的单元名（引用名里用）
pub(super) fn short_label(label: &str) -> String {
    let t: String = label.chars().filter(|c| !matches!(c, '〔' | '〕' | '［' | '］' | '【' | '】')).collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = t.replace('\u{3000}', " ");
    let chars: Vec<char> = t.chars().collect();
    if chars.len() > 24 { chars[..24].iter().collect::<String>() + "…" } else { t }
}
