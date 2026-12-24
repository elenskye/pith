//! 文字写进 BibTeX 的字段：转义、题名大小写保护、人名。交出去的花括号总是配平的。

use std::sync::LazyLock;

use regex::Regex;

use crate::text::{detect_lang, is_han};

/// Zotero 题名里的格式标签
static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)<(i|b|sub|sup|sc)>|<span[^>]*small-caps[^>]*>|</(i|b|sub|sup|sc|span)>"#).unwrap());
static SUFFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:(?i:jr|sr)|[IVX]+|\d(?:st|nd|rd|th))\.?$").unwrap());

/// 普通字段
pub fn text(s: &str) -> String {
    marked(s, |t, _| escape(t))
}

/// 题名类字段：样式会把题名改成小写，含大写的词用花括号护住（照 Zotero：首词只有首字母大写的不护）
pub fn title(s: &str) -> String {
    let mut first = true;
    marked(s, |t, grouped| {
        let mut out = String::new();
        let mut rest = t;
        let in_word = |c: char| c.is_alphanumeric() && !is_han(c);
        while let Some(head) = rest.chars().next() {
            let word = in_word(head);
            let (run, tail) = rest.split_at(rest.find(|c| in_word(c) != word).unwrap_or(rest.len()));
            rest = tail;
            if !word {
                out.push_str(&escape(run));
                first &= !run.chars().any(is_han);
                continue;
            }
            let upper = run.chars().filter(|c| c.is_uppercase()).count();
            let guard = !grouped && upper > 0 && !(first && upper == 1 && head.is_uppercase());
            out.push_str(&if guard { format!("{{{run}}}") } else { run.to_string() });
            first = false;
        }
        out
    })
}

/// 网址、DOI：原样；会弄坏花括号配平的那几个换成百分号编码
pub fn verbatim(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().chars() {
        match c {
            '{' => out.push_str("%7B"),
            '}' => out.push_str("%7D"),
            '\\' => out.push_str("%5C"),
            c if c.is_whitespace() || c.is_control() => out.push_str("%20"),
            c => out.push(c),
        }
    }
    out
}

/// 页码：各种横线都写成 `--`
pub fn pages(s: &str) -> String {
    static DASH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*[-‐‑‒–—―−－]+\s*").unwrap());
    DASH.split(s.trim()).map(escape).collect::<Vec<_>>().join("--")
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev = None;
    for c in s.chars() {
        let c = if c.is_whitespace() { ' ' } else { c };
        match c {
            ' ' if prev == Some(' ') => {}
            // 连着的两个减号会排成短横
            '-' if prev == Some('-') => out.push_str("{}-"),
            '&' | '%' | '$' | '#' | '_' => {
                out.push('\\');
                out.push(c);
            }
            // `\{` 在 BibTeX 数括号时照样算一个，单独出现就不配平了
            '{' => out.push_str("{\\textbraceleft}"),
            '}' => out.push_str("{\\textbraceright}"),
            '\\' => out.push_str("{\\textbackslash}"),
            '~' => out.push_str("{\\textasciitilde}"),
            '^' => out.push_str("{\\textasciicircum}"),
            '<' => out.push_str("{\\textless}"),
            '>' => out.push_str("{\\textgreater}"),
            '|' => out.push_str("{\\textbar}"),
            c if c.is_control() => continue,
            c => out.push(c),
        }
        prev = Some(c);
    }
    out
}

/// 格式标签换成命令；没有成对的整串当普通文字。`write` 收到的第二个参数：这一段在不在命令的花括号里
fn marked(s: &str, mut write: impl FnMut(&str, bool) -> String) -> String {
    let mut stack: Vec<String> = Vec::new();
    let mut paired = true;
    let tags: Vec<_> = TAGS.captures_iter(s).map(|m| {
        let whole = m.get(0).unwrap();
        if let Some(close) = m.get(2) {
            paired &= stack.pop().is_some_and(|open| open == close.as_str().to_ascii_lowercase());
            (whole.range(), "}".to_string())
        } else {
            let open = m.get(1).map_or("span".into(), |t| t.as_str().to_ascii_lowercase());
            let command = match open.as_str() {
                "i" => "\\textit{",
                "b" => "\\textbf{",
                "sub" => "\\textsubscript{",
                "sup" => "\\textsuperscript{",
                _ => "\\textsc{",
            };
            stack.push(open);
            (whole.range(), command.to_string())
        }
    }).collect();
    if !paired || !stack.is_empty() {
        return write(s, false);
    }
    let (mut out, mut at, mut depth) = (String::new(), 0, 0usize);
    for (range, command) in tags {
        out.push_str(&write(&s[at..range.start], depth > 0));
        depth = if command == "}" { depth - 1 } else { depth + 1 };
        out.push_str(&command);
        at = range.end;
    }
    out.push_str(&write(&s[at..], depth > 0));
    out
}

/// 一个人：西文 `姓, 名`；中日韩的整名、机构整个包花括号（不包的话空格、and 会被当成分隔）
pub fn person(family: Option<&str>, given: Option<&str>, literal: Option<&str>) -> Option<String> {
    let clean = |s: Option<&str>| s.map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    let (family, given, literal) = (clean(family), clean(given), clean(literal));
    let (family, given) = match (family, given, literal) {
        (Some(f), Some(g), _) => (f, g),
        (Some(one), None, _) | (None, Some(one), _) | (None, None, Some(one)) => return Some(format!("{{{}}}", escape(&one))),
        (None, None, None) => return None,
    };
    let whole = format!("{family}{given}");
    if matches!(detect_lang(&whole), Some("zh" | "ja" | "ko")) && !whole.chars().any(|c| c.is_ascii_alphabetic()) {
        return Some(format!("{{{}}}", escape(&whole)));
    }
    let guard = |s: &str| if s.contains(',') || s.split_whitespace().any(|w| w.eq_ignore_ascii_case("and")) { format!("{{{}}}", escape(s)) } else { escape(s) };
    // 库里照 Zotero 把后缀写在名后面（John, Jr.），BibTeX 要它在中间
    if let Some((name, suffix)) = given.split_once(',').map(|(n, s)| (n.trim(), s.trim())).filter(|(n, s)| !n.is_empty() && SUFFIX.is_match(s)) {
        return Some(format!("{}, {}, {}", surname(&family, guard), escape(suffix), guard(name)));
    }
    Some(format!("{}, {}", surname(&family, guard), guard(&given)))
}

/// BibTeX 把姓里最后一个小写开头的词以前全当前缀（Ortega y Gasset 只剩 Gasset），所以中间有小写词的把前缀后面那段包起来
fn surname(family: &str, guard: impl Fn(&str) -> String) -> String {
    let words: Vec<&str> = family.split_whitespace().collect();
    let lower = |w: &&str| w.chars().find(|c| c.is_alphabetic()).is_some_and(char::is_lowercase);
    let lead = words.iter().take_while(|w| lower(w)).count();
    if words[lead..].iter().any(lower) && !family.contains(',') {
        let rest = format!("{{{}}}", escape(&words[lead..].join(" ")));
        return words[..lead].iter().map(|w| escape(w)).chain([rest]).collect::<Vec<_>>().join(" ");
    }
    guard(family)
}
