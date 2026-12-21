//! 题录里写着的本机附件：BibTeX `file`（JabRef `描述:路径:类型`，Zotero / Better BibTeX 的 `路径` 或 `标题:路径:application/pdf`，
//! 多个用 `;` 分开，`\:` `\;` `\\` 转义）、RIS `L1`（一行一个）。只认路径和 `file://`；`http(s)://` 这类网址不当附件。
//! 这里只拆字，不碰文件；按题录所在文件夹解相对路径、查能不能收、复制由写入层做。

use std::collections::BTreeMap;

/// 存这段文字的字段和分隔符
const FIELDS: [(&str, char); 2] = [("bibtex:file", ';'), ("ris:L1", '\n')];

#[derive(Debug, Clone, PartialEq)]
pub struct FileLink {
    /// 原样的这一段（没收进来时照原样留在字段里）
    pub raw: String,
    /// 解出的本机路径（可能是相对的、`~/` 开头的、Windows 写法的）；网址是 None
    pub path: Option<String>,
}

/// 这条记录的附件字段：（字段名，逐段）
pub fn file_links(fields: &BTreeMap<String, String>) -> Option<(&'static str, Vec<FileLink>)> {
    let (key, sep) = FIELDS.iter().find(|(k, _)| fields.contains_key(*k))?;
    let v = &fields[*key];
    let segs = if *sep == ';' { split_unescaped(v, ';') } else { v.lines().map(str::to_string).collect() };
    let links: Vec<FileLink> = segs
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(|raw| FileLink { path: if *sep == ';' { bibtex_path(&raw) } else { local(raw.trim()) }, raw })
        .collect();
    (!links.is_empty()).then_some((*key, links))
}

/// 没收进来的几段拼回字段的值；都收了是 None
pub fn rest_value(key: &str, kept: &[&FileLink]) -> Option<String> {
    let sep = if key == "ris:L1" { "\n" } else { ";" };
    (!kept.is_empty()).then(|| kept.iter().map(|l| l.raw.as_str()).collect::<Vec<_>>().join(sep))
}

/// 按没转义的 `sep` 切开，各段保留原样（转义不解）
fn split_unescaped(s: &str, sep: char) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            out.last_mut().unwrap().push(c);
            if let Some(n) = chars.next() {
                out.last_mut().unwrap().push(n);
            }
        } else if c == sep {
            out.push(String::new());
        } else {
            out.last_mut().unwrap().push(c);
        }
    }
    out
}

/// 一段 `file` → 路径：按没转义的 `:` 切开、解转义；盘符（单个字母、后面接 `\` 或 `/`）并回去
fn bibtex_path(seg: &str) -> Option<String> {
    let mut parts: Vec<String> = vec![String::new()];
    let mut chars = seg.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek().is_some_and(|n| matches!(n, '\\' | ':' | ';' | '{' | '}')) => parts.last_mut().unwrap().push(chars.next().unwrap()),
            ':' => parts.push(String::new()),
            _ => parts.last_mut().unwrap().push(c),
        }
    }
    let mut merged: Vec<String> = Vec::new();
    for p in parts {
        // 盘符：`C` + `\Users…`（`file:///C` + `/…` 也算）；`file` + `///…`、`https` + `//…`（没转义的网址，并回去才认得出不是本机路径）
        let glue = merged.last().is_some_and(|l| {
            let l = l.trim();
            let drive = l.chars().last().is_some_and(|c| c.is_ascii_alphabetic()) && (l.len() == 1 || l[..l.len() - 1].ends_with('/'));
            let scheme = l.len() > 1 && l.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
            (drive && p.starts_with(['\\', '/'])) || ((scheme || l.to_ascii_lowercase().ends_with("file")) && p.starts_with("//"))
        });
        if glue {
            let last = merged.last_mut().unwrap();
            last.push(':');
            last.push_str(&p);
        } else {
            merged.push(p);
        }
    }
    let path = match merged.len() {
        1 => merged.remove(0),
        // `:papers/a.pdf`：前面空着的是描述，后面是路径（不当成类型）
        2 if !merged[0].trim().is_empty() && looks_like_type(&merged[1]) => merged.remove(0),
        2 => merged.remove(1),
        // 描述:路径:类型；路径里没转义的冒号并回去
        n => merged[1..n - 1].join(":"),
    };
    local(path.trim())
}

/// `application/pdf`、`PDF`、`pdf` 这类类型写法
fn looks_like_type(s: &str) -> bool {
    let s = s.trim();
    if s.is_empty() {
        return true;
    }
    let mime = s.split_once('/').is_some_and(|(a, b)| {
        !a.is_empty() && a.chars().all(|c| c.is_ascii_alphabetic()) && !b.is_empty() && b.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    });
    mime || (s.len() <= 12 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == ' '))
}

/// 路径或 `file://` 写法 → 本机路径；别的网址（`http(s)://`、`internal-pdf://` 之类）是 None
fn local(s: &str) -> Option<String> {
    if s.is_empty() {
        return None;
    }
    let low = s.to_ascii_lowercase();
    if let Some(rest) = low.starts_with("file:").then(|| &s[5..]) {
        // file://<主机>/…：主机只认空的和 localhost，别的机器上的不当本机路径
        let rest = match rest.strip_prefix("//") {
            Some(r) if r.starts_with('/') => r,
            Some(r) if r.len() > 9 && r[..9].eq_ignore_ascii_case("localhost") && r[9..].starts_with('/') => &r[9..],
            Some(_) => return None,
            None => rest,
        };
        let p = crate::import::commands::percent_decode(rest);
        // file:///C:/x.pdf
        let b = p.as_bytes();
        let p = if b.len() > 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' { p[1..].to_string() } else { p };
        return (!p.is_empty()).then_some(p);
    }
    let scheme = s.split_once("://").is_some_and(|(a, _)| a.len() > 1 && a.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c)));
    (!scheme).then(|| s.to_string())
}

/// Windows 写法的绝对路径（`C:\…`、`C:/…`、`\\server\…`）：在这台 Mac 上不会有，也不按题录的文件夹去解
pub fn windows_absolute(p: &str) -> bool {
    let b = p.as_bytes();
    (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')) || p.starts_with("\\\\")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::formats::{Format, parse};

    fn bib(file: &str) -> Vec<FileLink> {
        let p = parse(Format::Bibtex, &format!("@article{{k, title = {{T}}, file = {{{file}}}}}")).unwrap();
        file_links(&p.records[0].fields).unwrap().1
    }

    fn paths(v: &[FileLink]) -> Vec<Option<&str>> {
        v.iter().map(|l| l.path.as_deref()).collect()
    }

    #[test]
    fn jabref_zotero_and_bbt_shapes() {
        // JabRef：描述:路径:类型，描述可以是空的
        assert_eq!(paths(&bib(":papers/smith2019.pdf:PDF")), [Some("papers/smith2019.pdf")]);
        assert_eq!(paths(&bib("Full text:/Users/a/Doc/x.pdf:PDF")), [Some("/Users/a/Doc/x.pdf")]);
        // Zotero 自带导出 / Better BibTeX
        assert_eq!(paths(&bib("Full Text PDF:/Users/a/files/Smith - 2019.pdf:application/pdf")), [Some("/Users/a/files/Smith - 2019.pdf")]);
        assert_eq!(paths(&bib("/Users/a/files/x.pdf")), [Some("/Users/a/files/x.pdf")]);
        assert_eq!(paths(&bib("/Users/a/x.pdf:application/pdf")), [Some("/Users/a/x.pdf")]);
        // 多个附件、http 不处理、原样保留每段
        let v = bib("Snapshot:https\\://example.com/a.html:text/html;/Users/a/x.pdf; Full Text:y.pdf:PDF");
        assert_eq!(paths(&v), [None, Some("/Users/a/x.pdf"), Some("y.pdf")]);
        assert_eq!(v[0].raw, "Snapshot:https\\://example.com/a.html:text/html");
        assert_eq!(rest_value("bibtex:file", &[&v[0], &v[2]]).as_deref(), Some("Snapshot:https\\://example.com/a.html:text/html;Full Text:y.pdf:PDF"));
        assert_eq!(rest_value("bibtex:file", &[]), None);
    }

    #[test]
    fn escapes_windows_and_file_urls() {
        // 转义：路径里的 : ; \
        assert_eq!(paths(&bib(":a\\:b\\;c.pdf:PDF")), [Some("a:b;c.pdf")]);
        // Windows 盘符（转义的、没转义的）不切错
        assert_eq!(paths(&bib("Full Text PDF:C\\:\\\\Users\\\\a\\\\x.pdf:application/pdf")), [Some("C:\\Users\\a\\x.pdf")]);
        assert_eq!(paths(&bib("C\\:\\\\Users\\\\a\\\\x.pdf")), [Some("C:\\Users\\a\\x.pdf")]);
        assert_eq!(paths(&bib("Title:C:\\Users\\a\\x.pdf:application/pdf")), [Some("C:\\Users\\a\\x.pdf")]);
        assert_eq!(paths(&bib("C:/Users/a/x.pdf")), [Some("C:/Users/a/x.pdf")]);
        assert!(windows_absolute("C:\\Users\\a\\x.pdf") && windows_absolute("D:/x.pdf") && !windows_absolute("/Users/a") && !windows_absolute("a:b.pdf"));
        // file://（转义的、没转义的，百分号编码、localhost、Windows）
        assert_eq!(paths(&bib(":file\\:///Users/a/%E8%AE%BA%E6%96%87%201.pdf:PDF")), [Some("/Users/a/论文 1.pdf")]);
        assert_eq!(paths(&bib("file:///Users/a/x.pdf")), [Some("/Users/a/x.pdf")]);
        assert_eq!(paths(&bib("file://localhost/Users/a/x.pdf")), [Some("/Users/a/x.pdf")]);
        assert_eq!(paths(&bib("file:///C:/a/x.pdf")), [Some("C:/a/x.pdf")]);
        assert_eq!(local("internal-pdf://123/x.pdf"), None);
        assert_eq!(local("HTTPS://e.org/x.pdf"), None);
        // 没转义的网址、别的机器上的 file:// 不当本机路径；`:路径` 前面空着的是描述
        assert_eq!(paths(&bib("https://example.org/a.pdf")), [None]);
        assert_eq!(paths(&bib("Full Text:https://example.org/a.pdf:application/pdf")), [None]);
        assert_eq!(local("file://server/share/a.pdf"), None);
        assert_eq!(local("file://localhostx/a.pdf"), None);
        assert_eq!(paths(&bib(":papers/a.pdf")), [Some("papers/a.pdf")]);
        assert_eq!(paths(&bib("papers/a.pdf:PDF")), [Some("papers/a.pdf")]);
    }

    #[test]
    fn ris_l1_lines() {
        let p = parse(
            Format::Ris,
            "TY  - JOUR\nTI  - T\nL1  - /Users/a/x.pdf\nL1  - file:///Users/a/y%20z.pdf\nL1  - https://e.org/x.pdf\nL1  - rel/w.pdf\nER  - \n",
        )
        .unwrap();
        let (key, v) = file_links(&p.records[0].fields).unwrap();
        assert_eq!(key, "ris:L1");
        assert_eq!(paths(&v), [Some("/Users/a/x.pdf"), Some("/Users/a/y z.pdf"), None, Some("rel/w.pdf")]);
        assert_eq!(rest_value(key, &[&v[2]]).as_deref(), Some("https://e.org/x.pdf"));
        let none = parse(Format::Ris, "TY  - JOUR\nTI  - T\nER  - \n").unwrap();
        assert!(file_links(&none.records[0].fields).is_none());
    }
}
