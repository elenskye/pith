use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use engine_word::{images, neutral::{self, Block, Inline}};
use pulldown_cmark::{BrokenLink, CowStr, Event, Options, Parser, Tag, TagEnd};
use regex::Regex;
use yaml_rust2::Yaml;

use crate::import::commands::percent_decode;
use crate::notes::markdown::{split_head, yaml};

use crate::Studio;

use super::Problem;
use super::cite::{Absent, Bibliography};
use super::data::DataScope;
use super::metrics::{self, Data, Filler, Fill, Loaded, Masked, Metrics};
use super::numbers::{self, Seg};
use super::record::DataRecord;
use zotero_import::util::sha256_hex;
use super::style_notes::{self, FormatNote};

pub(super) const OUTLINE: &str = "大纲.md";
pub(super) const REFERENCES: &str = "参考文献.md";

pub(super) struct Manuscript {
    pub(super) sections: Vec<(Option<String>, Vec<Block>)>,
    pub(super) title: String,
    pub(super) fields: BTreeMap<String, String>,
    pub(super) format_notes: Vec<FormatNote>,
    pub(super) chapter_hashes: BTreeMap<String, String>,
    /// 读进来的大纲、参考文献原文
    pub(super) outline: Option<String>,
    pub(super) references: Option<String>,
    /// 读进来的各章原文，不含大纲和参考文献
    pub(super) texts: BTreeMap<String, String>,
    pub(super) citations: usize,
    pub(super) notices: Vec<String>,
    pub(super) warnings: Vec<String>,
    /// 用的数据和填了哪些；没写「数据」是 `None`
    pub(super) data: Option<DataRecord>,
    /// 读到的那份数据的原文
    pub(super) data_bytes: Vec<u8>,
    pub(super) terms: Vec<String>,
    /// 手写的数字里要核对的（写了「数据」才查）
    pub(super) numbers: Vec<numbers::Finding>,
    /// 正文的数字核了多少
    pub(super) cover: Covered,
    /// 数据在验收以后变过：要说的话
    pub(super) unaccepted: Option<String>,
    /// 公式里的占位符（也在 `warnings` 里）
    pub(super) reminders: Vec<String>,
}

/// 正文的数字：占位符几处、填了几处，手写的几个、比过几个
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Covered {
    pub(super) slots: usize,
    pub(super) filled: usize,
    pub(super) hand: numbers::Cover,
}

/// 各章照大纲的先后，空的也在；不含参考文献
pub(super) fn order(sections: &[(Option<String>, Vec<Block>)]) -> Vec<String> {
    sections.iter().filter_map(|(file, _)| file.clone()).filter(|file| file != REFERENCES).collect()
}

/// 大纲读出来的
#[derive(Default)]
pub(super) struct Outline {
    fields: BTreeMap<String, String>,
    format_notes: Vec<FormatNote>,
    sections: Vec<Section>,
    /// 头里的「数据」：（行号, 路径），值不是一行文字的已经列进问题、路径是 `None`
    data: Option<(usize, Option<String>)>,
    /// 头里的「术语」：改提交稿时不许丢的词
    pub(super) terms: Vec<String>,
    /// 头里的「验收」：（行号, 验收过的那份数据的 SHA-256）。写法不对的已经列进问题，只留行号
    pub(super) accepted: Option<(usize, Option<String>)>,
}

impl Outline {
    pub(super) fn chapters(&self) -> impl Iterator<Item = (&str, &Path)> {
        self.sections.iter().filter_map(|section| match section {
            Section::Chapter(file, path) => Some((file.as_str(), path.as_path())),
            _ => None,
        })
    }

    /// 写了「验收」、数据又不是验收过的那份：要说的话
    pub(super) fn unaccepted(&self, data: &Data) -> Option<String> {
        let (_, Some(accepted)) = self.accepted.as_ref()? else { return None };
        let now = data.ready().filter(|loaded| loaded.sha256 != *accepted)?;
        Some(format!("数据 {} 在验收以后变过：重新核对，站主重新验收后把「验收」改成现在的 {}。", now.path, now.sha256))
    }

    /// 读「数据」指的那份，只读这一次。问题进 `problems`
    pub(super) fn load_data(&self, studio: &Studio, scope: &DataScope, problems: &mut Vec<Problem>) -> Data {
        let Some((line, path)) = &self.data else { return Data::None };
        let Some(path) = path else { return Data::Bad };
        let bytes = match scope.read(studio, path) {
            Ok(bytes) => bytes,
            Err(message) => {
                problems.push(Problem::new(OUTLINE, *line, "data", message));
                return Data::Bad;
            }
        };
        match metrics::parse(&bytes) {
            Ok(metrics) => Data::Ready(Loaded { path: path.clone(), sha256: sha256_hex(&bytes), metrics, bytes }),
            Err(bad) => {
                problems.extend(bad.into_iter().map(|(line, message)| Problem::new(path, line, "data", message)));
                Data::Bad
            }
        }
    }
}

enum Section {
    Chapter(String, PathBuf),
    Toc,
    References,
}

const OPTIONS: Options = Options::ENABLE_TABLES.union(Options::ENABLE_STRIKETHROUGH).union(Options::ENABLE_TASKLISTS)
    .union(Options::ENABLE_FOOTNOTES).union(Options::ENABLE_MATH);

pub(super) fn events(md: &str) -> Vec<(Event<'_>, Range<usize>)> {
    // `![@key]` 是叹号后面跟引用，不当图片
    let broken_image = |link: BrokenLink<'_>| (md[link.span.clone()].starts_with("![") && !md[link.span].starts_with("![@"))
        .then_some((CowStr::Borrowed("\0"), CowStr::Borrowed("")));
    Parser::new_with_broken_link_callback(md, OPTIONS, Some(broken_image)).into_offset_iter().collect()
}

/// 照 Markdown 的规矩会悄悄不见、走样的：表格一行比表头多出来的格子、图题里的公式和脚注号、没认成表格的表格、被切断的公式。逐处退回
pub(super) fn dropped(masked: &Masked<'_>, events: &[(Event<'_>, Range<usize>)], file: &str, problems: &mut Vec<Problem>) {
    let md = masked.text.as_ref();
    static RULE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\s>]*\|?\s*:?-+:?\s*(?:\|\s*:?-+:?\s*)*\|?\s*$").unwrap());
    let (mut picture, mut table, mut cell) = (0, false, 0);
    // 没配成链接、图片的左括号（在哪, 是不是 `![`），和这一段里的脚注号
    let (mut open, mut notes) = (Vec::new(), Vec::new());
    // 落在正文里的 `$$`：单数的是开头，双数的是收尾，一个公式只说一次
    let (mut code, mut dollars, mut ruled) = (false, 0, 0);
    for (event, span) in events {
        match event {
            Event::Start(Tag::CodeBlock(_)) => code = true,
            Event::End(TagEnd::CodeBlock) => code = false,
            Event::Start(Tag::Table(_)) => table = true,
            Event::End(TagEnd::Table) => table = false,
            Event::Start(Tag::Paragraph | Tag::Heading { .. } | Tag::Item | Tag::TableCell) => {
                open.clear();
                notes.clear();
            }
            _ => {}
        }
        if let Event::Text(_) = event && !code {
            let from = span.start - usize::from(md[..span.start].ends_with('$'));
            for (at, _) in md[from..span.end].match_indices("$$").filter(|(at, _)| !escaped(md, from + at)) {
                dollars += 1;
                if dollars % 2 == 1 {
                    problems.push(Problem::new(file, line_at(md, from + at), "layout",
                        "这个 $$ 公式没认出来，会排成一串字。中间别空行，行首别写 -、+、#、>、1. 或单独的 =，挪到上一行末尾。"));
                }
            }
            let start = md[..span.start].rfind('\n').map_or(0, |at| at + 1);
            let line = md[start..].lines().next().unwrap_or_default();
            let above = md[..start].trim_end_matches('\n').rsplit('\n').next().unwrap_or_default();
            if !table && start != ruled && start > 0 && line.contains('|') && above.contains('|') && RULE.is_match(line) {
                ruled = start;
                problems.push(Problem::new(file, line_at(md, start), "layout", "这张表格没认出来，会排成一段字。表格前面空一行，分隔行的格数和表头写成一样。").unread());
            }
        }
        match event {
            Event::Start(Tag::TableCell) => cell = span.end,
            Event::End(TagEnd::TableRow) => {
                let rest = masked.raw(cell..span.end).trim_matches(|c: char| c == '|' || c.is_whitespace());
                if !rest.is_empty() {
                    problems.push(Problem::new(file, line_at(md, span.start), "layout", format!(
                        "表格这一行比表头多出格子，多的排不进 Word：「{}」。补上表头，或把格子里的竖线写成 \\|。", numbers::clip(rest),
                    )).unread());
                }
            }
            Event::Start(Tag::Image { .. }) => picture += 1,
            Event::End(TagEnd::Image) => picture -= 1,
            Event::InlineMath(_) | Event::DisplayMath(_) if picture > 0 => problems.push(Problem::new(file, line_at(md, span.start), "image",
                format!("图题里排不了公式 {}，改成普通的字，或移到正文里。", masked.raw(span.clone())))),
            // 图题里有脚注号，整张图都不认，两头的方括号成了字：自己配对，后面跟着地址或引用名的才是图
            Event::FootnoteReference(_) => notes.push(span),
            Event::Text(text) if !escaped(md, span.start) => match text.as_ref() {
                mark @ ("[" | "![") => open.push((span.start, mark == "![")),
                "]" => {
                    let rest = &md[span.end..];
                    // 链接只认后面真是地址的：`[甲[^1]](见下)` 是普通的字
                    let address = || match rest.strip_prefix('(').and_then(|rest| rest.split_once(')')) {
                        Some((to, _)) => {
                            let to = to.split_whitespace().next().unwrap_or_default();
                            let file = to.split(['#', '?']).next().and_then(|path| path.rsplit_once('.')).is_some_and(|(_, kind)| (2..=5).contains(&kind.len()) && kind.chars().all(|c| c.is_ascii_alphanumeric()) && kind.contains(|c: char| c.is_ascii_alphabetic()));
                            to.contains("://") || ["#", "/", "./", "../"].iter().any(|head| to.starts_with(head)) || to.strip_prefix('.').is_some_and(|name| name.starts_with(|c: char| c.is_ascii_alphabetic())) || to.starts_with("mailto:") || file
                        }
                        // `[说明][site]`：下面写了这个名字的地址才是链接
                        None => rest.strip_prefix('[').and_then(|rest| rest.split_once(']')).is_some_and(|(label, _)| !label.starts_with(['^', '@']) && defined(md, label)),
                    };
                    let found = match open.pop() {
                        Some((at, true)) if rest.starts_with('(') || rest.starts_with('[') && !rest.starts_with("[^") && !rest.starts_with("[@") => Some((at, "image", "图题")),
                        Some((at, false)) if address() => Some((at, "layout", "链接的文字")),
                        _ => None,
                    };
                    if let Some((at, kind, place)) = found {
                        for note in notes.split_off(notes.partition_point(|note| note.start < at)) {
                            problems.push(Problem::new(file, line_at(md, note.start), kind,
                                format!("{place}里挂不了脚注 {}，{}。", masked.raw(note.clone()), if kind == "image" { "移到正文里" } else { "挪到链接后面" })));
                        }
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
}

/// 整块的 HTML 里有数：核数字的读不进去。排版另外整块退回。`p < 0.05` 的小于号不是标签
pub(super) fn walled(masked: &Masked<'_>, events: &[(Event<'_>, Range<usize>)], file: &str, problems: &mut Vec<Problem>) {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)<!--.*?-->|</?[A-Za-z](?:"[^"]*"|'[^']*'|[^<>"'])*>"#).unwrap());
    for (_, span) in events.iter().filter(|(event, _)| matches!(event, Event::Start(Tag::HtmlBlock))) {
        let text = TAG.replace_all(masked.raw(span.clone()), " ");
        if text.contains("{{") || text.contains(|c: char| c.is_numeric()) {
            problems.push(Problem::new(file, line_at(&masked.text, span.start), "layout", "这块 HTML 里的数没核对，改成 Markdown。").unread());
        }
    }
}

/// 有没有 `[名字]: 地址` 这一行，代码块里的不算
fn defined(md: &str, label: &str) -> bool {
    let fold = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    Parser::new_ext(md, OPTIONS).reference_definitions().iter().any(|(name, _)| fold(name) == fold(label))
}

fn escaped(md: &str, at: usize) -> bool {
    md[..at].bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1
}

pub(super) fn line_at(md: &str, at: usize) -> usize {
    md.as_bytes()[..at].iter().filter(|&&b| b == b'\n').count() + 1
}

fn md_path(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
}

/// [`local_path`]：文件在不在都看不出来
pub(super) const UNREADABLE: &str = "读不了文件。";

pub(super) fn local_path(root: &Path, rel: &str) -> Result<PathBuf, &'static str> {
    let path = Path::new(rel);
    if rel.is_empty() || rel.contains(['\\', '\0']) || rel.split('/').next().is_some_and(|first| first.contains(':'))
        || path.components().any(|seg| !matches!(seg, Component::CurDir | Component::Normal(_)))
    {
        return Err("请用报告文件夹内的相对路径。");
    }
    match root.join(path).canonicalize() {
        Ok(path) if !path.starts_with(root) => Err("路径指到了报告文件夹外。"),
        Ok(path) if path.is_file() => Ok(path),
        Ok(_) => Err("找不到文件。"),
        Err(e) if e.kind() == ErrorKind::NotFound => Err("找不到文件。"),
        Err(_) => Err(UNREADABLE),
    }
}

pub(super) fn read_optional(root: &Path, file: &str, kind: &'static str, problems: &mut Vec<Problem>) -> Option<String> {
    match fs::symlink_metadata(root.join(file)) {
        Err(e) if e.kind() == ErrorKind::NotFound => return None,
        _ => {}
    }
    match local_path(root, file).and_then(|path| fs::read_to_string(path).map_err(|_| "读不了 Markdown。")) {
        Ok(md) => Some(md),
        Err(message) => {
            problems.push(Problem { unread: file == OUTLINE, ..Problem::new(file, 0, kind, message) });
            None
        }
    }
}

fn natural_order(a: &str, b: &str) -> Ordering {
    static RUNS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9]+|[^0-9]+").unwrap());
    let mut bs = RUNS.find_iter(b);
    for a in RUNS.find_iter(a) {
        let Some(b) = bs.next() else { return Ordering::Greater };
        let (a, b) = (a.as_str(), b.as_str());
        let cmp = if a.as_bytes()[0].is_ascii_digit() && b.as_bytes()[0].is_ascii_digit() {
            let (a, b) = (a.trim_start_matches('0'), b.trim_start_matches('0'));
            a.len().cmp(&b.len()).then_with(|| a.cmp(b))
        } else {
            a.cmp(b)
        };
        if cmp != Ordering::Equal {
            return cmp;
        }
    }
    if bs.next().is_some() { Ordering::Less } else { a.cmp(b) }
}

/// 大纲头里指数据文件的那一项：是配置，不当封面字段
const DATA: &str = "数据";
/// 降重、改文风时不许丢的词，同样是配置
const TERMS: &str = "术语";
/// 站主验收过的那份数据的 SHA-256，同样是配置
const ACCEPTED: &str = "验收";

/// 「术语」：一列词，或用顿号、逗号、分号隔开的一行字。不是词的交回 `None`
fn terms(value: &Yaml) -> Option<Vec<String>> {
    let words: Vec<&str> = match value {
        Yaml::Null => Vec::new(),
        Yaml::String(s) => s.split(['、', '，', ',', '；', ';', '\n']).collect(),
        Yaml::Array(list) => list.iter().filter(|item| !matches!(item, Yaml::Null)).map(Yaml::as_str).collect::<Option<_>>()?,
        _ => return None,
    };
    let mut out: Vec<String> = Vec::new();
    for word in words.into_iter().map(str::trim).filter(|word| !word.is_empty()) {
        if !out.iter().any(|seen| seen == word) {
            out.push(word.into());
        }
    }
    Some(out)
}

pub(super) fn outline(root: &Path, md: Option<&str>, problems: &mut Vec<Problem>) -> Outline {
    let mut data = None;
    let mut protected = Vec::new();
    let mut accepted = None;
    let mut fields = BTreeMap::new();
    let mut format_notes = Vec::new();
    let mut sections = Vec::new();
    let (mut chapters, mut references) = (0, false);
    if let Some(md) = md {
        match split_head(md) {
            Err(message) => problems.push(Problem::new(OUTLINE, 1, "layout", message).unread()),
            Ok((head, body)) => {
                metrics::forbid(head, 2, OUTLINE, "大纲的头里", problems);
                match yaml(head) {
                    Err(message) => problems.push(Problem::new(OUTLINE, 1, "layout", message)),
                    Ok(yaml) => {
                        let line_of = |key: &str| head.lines().position(|l| l.trim_start_matches(['"', '\'']).starts_with(key)).map_or(1, |i| i + 2);
                        for (key, value) in yaml.as_hash().into_iter().flatten() {
                            let Some(key) = key.as_str() else { continue };
                            if key == DATA {
                                let line = line_of(DATA);
                                match value {
                                    Yaml::Null => {}
                                    Yaml::String(s) if s.trim().is_empty() => {}
                                    Yaml::String(s) => data = Some((line, Some(s.trim().to_string()))),
                                    _ => {
                                        problems.push(Problem::new(OUTLINE, line, "data", "「数据」只写一个文件路径。"));
                                        data = Some((line, None));
                                    }
                                }
                                continue;
                            }
                            if key == ACCEPTED {
                                let line = line_of(ACCEPTED);
                                let said = match value {
                                    Yaml::Null => continue,
                                    Yaml::String(s) | Yaml::Real(s) => s.trim().to_lowercase(),
                                    _ => String::new(),
                                };
                                if said.is_empty() && matches!(value, Yaml::String(_)) {
                                    continue;
                                }
                                let whole = said.len() == 64 && said.bytes().all(|b| b.is_ascii_hexdigit());
                                if !whole {
                                    problems.push(Problem::new(OUTLINE, line, "data",
                                        "「验收」要写数据文件完整的 SHA-256：64 位十六进制，不加别的字。pith_report_check 交回的 sha256 就是。"));
                                }
                                accepted = Some((line, whole.then_some(said)));
                                continue;
                            }
                            if key == TERMS {
                                match terms(value) {
                                    Some(words) => protected = words,
                                    None => problems.push(Problem::new(OUTLINE, line_of(TERMS), "layout",
                                        "「术语」写成一列词，或用顿号隔开的一行字；数字加引号。")),
                                }
                                continue;
                            }
                            let value = match value {
                                Yaml::String(s) | Yaml::Real(s) => s.clone(),
                                Yaml::Integer(n) => n.to_string(),
                                Yaml::Boolean(b) => b.to_string(),
                                Yaml::Null => String::new(),
                                _ => continue,
                            };
                            fields.insert(key.into(), value);
                        }
                        format_notes = style_notes::parse_notes(head, &yaml, problems);
                    }
                }
                let events = events(body);
                for (i, (event, span)) in events.iter().enumerate() {
                    match event {
                        Event::Start(Tag::Item) if toc_item(&events[i + 1..]) => sections.push(Section::Toc),
                        Event::Start(Tag::Link { dest_url, .. }) => {
                            let end = dest_url.find(['#', '?']).unwrap_or(dest_url.len());
                            let file = percent_decode(&dest_url[..end]);
                            if !md_path(Path::new(&file)) {
                                continue;
                            }
                            let line = line_at(md, md.len() - body.len() + span.start);
                            if end < dest_url.len() {
                                chapters += 1;
                                problems.push(Problem::new(OUTLINE, line, "layout", "章节链接只写文件路径，不加片段或查询参数。").unread());
                                continue;
                            }
                            let rel = Path::new(&file);
                            let ref_file = rel.strip_prefix(".").unwrap_or(rel) == Path::new(REFERENCES);
                            if ref_file {
                                if references {
                                    problems.push(Problem::new(OUTLINE, line, "layout", "参考文献链接重复。"));
                                } else {
                                    sections.push(Section::References);
                                    references = true;
                                }
                                continue;
                            }
                            chapters += 1;
                            add_chapter(root, file, OUTLINE, line, &mut sections, problems);
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    if chapters == 0 {
        let listed = fs::read_dir(root).and_then(|entries| {
            entries.map(|entry| {
                let entry = entry?;
                let file = entry.file_name().into_string().ok();
                let directory = entry.file_type()?.is_dir();
                Ok(file.filter(|s| !directory && s != OUTLINE && s != REFERENCES && md_path(Path::new(s))))
            }).collect::<std::io::Result<Vec<_>>>()
        });
        match listed {
            Ok(listed) => {
                let mut files: Vec<_> = listed.into_iter().flatten().collect();
                files.sort_by(|a, b| natural_order(a, b));
                for file in files {
                    add_chapter(root, file.clone(), &file, 0, &mut sections, problems);
                }
            }
            Err(_) => problems.push(Problem::new("", 0, "layout", "列不出报告章节。").unread()),
        }
    }
    if !sections.iter().any(|section| matches!(section, Section::Chapter(..))) {
        problems.push(Problem::new("", 0, "layout", "报告里没有章节。").unread());
    }
    if !references {
        sections.push(Section::References);
    }
    Outline { fields, format_notes, sections, data, terms: protected, accepted }
}

fn toc_item(events: &[(Event<'_>, Range<usize>)]) -> bool {
    let (start, loose) = if matches!(events.first(), Some((Event::Start(Tag::Paragraph), _))) { (1, true) } else { (0, false) };
    let mut text = String::new();
    let is_toc = |text: &str| matches!(text.trim().to_ascii_lowercase().as_str(), "目录" | "contents" | "table of contents");
    for (i, (event, _)) in events.iter().enumerate().skip(start) {
        match event {
            Event::Text(t) => text.push_str(t),
            Event::Start(Tag::Emphasis | Tag::Strong) | Event::End(TagEnd::Emphasis | TagEnd::Strong) => {}
            Event::End(TagEnd::Paragraph) if loose => {
                return is_toc(&text) && matches!(events.get(i + 1), Some((Event::End(TagEnd::Item), _)));
            }
            Event::End(TagEnd::Item) if !loose => return is_toc(&text),
            _ => return false,
        }
    }
    false
}

fn add_chapter(root: &Path, file: String, at_file: &str, line: usize, sections: &mut Vec<Section>, problems: &mut Vec<Problem>) {
    match local_path(root, &file) {
        Ok(path) if path != root.join(OUTLINE) && path != root.join(REFERENCES) => {
            if sections.iter().any(|section| matches!(section, Section::Chapter(_, previous) if *previous == path)) {
                problems.push(Problem::new(at_file, line, "layout", format!("章节链接重复：{file}。")));
            } else {
                let file = path.strip_prefix(root).ok().and_then(Path::to_str).unwrap_or(&file).to_owned();
                sections.push(Section::Chapter(file, path));
            }
        }
        Ok(_) => problems.push(Problem::new(at_file, line, "layout", "大纲和参考文献不能当作章节。")),
        Err(message) => problems.push(Problem::new(at_file, line, "layout", format!("章节链接有误，{message}")).unread()),
    }
}

/// 大纲 YAML 里填进标题、封面的值（读回认「这段来自大纲」用；太短的不算）
pub(super) fn outline_values(root: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    let md = read_optional(root, OUTLINE, "layout", &mut problems);
    outline(root, md.as_deref(), &mut problems).fields.into_values().map(|v| v.trim().to_string()).filter(|v| v.chars().count() >= 2).collect()
}

pub(super) fn manuscript(
    studio: &Studio, scope: &DataScope, root: &Path, name: &str, props: &BTreeMap<String, String>,
    media: &mut BTreeMap<String, Vec<u8>>, problems: &mut Vec<Problem>,
) -> Manuscript {
    let mut chapter_hashes = BTreeMap::new();
    let outline_md = read_optional(root, OUTLINE, "layout", problems);
    if let Some(md) = &outline_md {
        chapter_hashes.insert(OUTLINE.into(), sha256_hex(md.as_bytes()));
    }
    let outline = outline(root, outline_md.as_deref(), problems);
    let data = outline.load_data(studio, scope, problems);
    let mut filler = Filler::new(&data);
    let blank = Metrics::new();
    let names = numbers::Names::new(data.ready().map_or(&blank, |loaded| &loaded.metrics));
    let unaccepted = outline.unaccepted(&data);
    let (mut hand_written, mut hand) = (Vec::new(), numbers::Cover::default());
    let mut reminders = Vec::new();
    let Outline { mut fields, format_notes, sections, terms, .. } = outline;
    let title = fields.get("title").filter(|s| !s.trim().is_empty())
        .or_else(|| fields.get("题目").filter(|s| !s.trim().is_empty())).cloned();
    if let Some(title) = &title {
        for key in ["题目", "title"] {
            if fields.get(key).is_none_or(|s| s.trim().is_empty()) {
                fields.insert(key.into(), title.clone());
            }
        }
    }
    let title = title.unwrap_or_else(|| name.into());
    let refs_md = read_optional(root, REFERENCES, "cite", problems);
    if let Some(md) = &refs_md {
        chapter_hashes.insert(REFERENCES.into(), sha256_hex(md.as_bytes()));
        metrics::forbid(md, 1, REFERENCES, "参考文献里", problems);
    }
    let mut bib = Bibliography::read(refs_md.as_deref(), problems);
    let lang = if props.get("PithLang").is_some_and(|s| s == "en") { engine_word::lang::Lang::En } else { engine_word::lang::Lang::Zh };
    let sup = props.get("PithCite").is_some_and(|s| s == "sup");
    let mut warnings = Vec::new();
    let mut section_blocks: Vec<(Option<String>, Vec<Block>)> = Vec::new();
    let mut texts = BTreeMap::new();
    let mut refs_slot = None;
    for section in sections {
        match section {
            Section::Chapter(file, path) => match fs::read_to_string(path) {
                Ok(md) => {
                    chapter_hashes.insert(file.clone(), sha256_hex(md.as_bytes()));
                    let masked = Masked::new(&md);
                    let events = events(&masked.text);
                    let fills = filler.scan(&masked, &events, &file, problems, &mut reminders);
                    let (found, cover) = numbers::check(&masked, &events, &file, &names);
                    hand_written.extend(found);
                    hand += cover;
                    let (blocks, notes) = chapter(&masked, &events, &fills, &file, root, &mut bib, Some(media), sup, lang, problems);
                    warnings.extend(notes.into_iter().map(|note| format!("{file}：{note}")));
                    section_blocks.push((Some(file.clone()), blocks));
                    texts.insert(file, md);
                }
                Err(_) => problems.push(Problem::new(&file, 0, "layout", "读不了章节 Markdown。")),
            }
            Section::Toc => section_blocks.push((None, vec![Block::Toc { title: None }])),
            Section::References => {
                refs_slot = Some(section_blocks.len());
                section_blocks.push((Some(REFERENCES.into()), Vec::new()));
            }
        }
    }
    let citations = bib.count;
    let (references, notices) = bib.finish(lang, &mut warnings);
    if let Some(slot) = refs_slot {
        section_blocks[slot].1 = references;
    } else if !references.is_empty() {
        section_blocks.push((Some(REFERENCES.into()), references));
    }
    let cover = Covered { slots: filler.slots, filled: filler.filled, hand };
    let used = filler.used;
    warnings.extend(reminders.iter().cloned());
    let (data, data_bytes) = match data {
        Data::Ready(Loaded { path, sha256, bytes, .. }) => (Some(DataRecord { path, sha256, filled: used }), bytes),
        _ => (None, Vec::new()),
    };
    Manuscript {
        sections: section_blocks, title, fields, format_notes, chapter_hashes, outline: outline_md, references: refs_md, texts,
        citations, notices, warnings, data, data_bytes, terms, numbers: hand_written, cover, unaccepted, reminders,
    }
}

/// 正文真引用过的文献，按引用先后；和排版走同一段代码，所以排版不算引用的（代码、公式里的）这里也不算
#[derive(Default, PartialEq)]
pub(super) struct Cited {
    /// 键、著录文字（Markdown 原文）、在参考文献.md 的第几行
    pub(super) entries: Vec<(String, String, usize)>,
    pub(super) unused: Vec<String>,
}

pub(super) fn citations(root: &Path, problems: &mut Vec<Problem>) -> Cited {
    cited(root, problems).cited
}

/// 同 [`citations`]，连同读进来的稿子
pub(super) struct Reading {
    pub(super) cited: Cited,
    /// 正文引了、没有著录的各处（也在 `problems` 里）
    pub(super) absent: Vec<Absent>,
    pub(super) outline: Outline,
    /// 大纲、参考文献、各章的原文
    pub(super) texts: BTreeMap<String, String>,
}

pub(super) fn cited(root: &Path, problems: &mut Vec<Problem>) -> Reading {
    let outline_md = read_optional(root, OUTLINE, "layout", problems);
    let outline = outline(root, outline_md.as_deref(), problems);
    let refs_md = read_optional(root, REFERENCES, "cite", problems);
    let mut bib = Bibliography::read(refs_md.as_deref(), problems);
    let mut texts = BTreeMap::new();
    for (file, path) in outline.chapters() {
        let Ok(md) = fs::read_to_string(path) else {
            problems.push(Problem::new(file, 0, "layout", "读不了章节 Markdown。"));
            continue;
        };
        let masked = Masked::new(&md);
        let mut found = Vec::new();
        chapter(&masked, &events(&masked.text), &[], file, root, &mut bib, None, false, engine_word::lang::Lang::Zh, &mut found);
        // 图片、标题、HTML 的问题和参考文献无关，留给排版说
        problems.extend(found.into_iter().filter(|p| p.kind == "cite"));
        texts.insert(file.to_string(), md);
    }
    problems.retain(|p| matches!(p.kind, "cite" | "layout"));
    let refs = refs_md.as_deref().unwrap_or_default();
    let line = |key: &str| refs.find(&format!("[@{key}]")).map_or(0, |at| line_at(refs, at));
    let absent = std::mem::take(&mut bib.absent);
    let (cited, unused) = bib.split();
    let cited = Cited {
        entries: cited.into_iter().map(|(key, entry)| (key.into(), entry.into(), line(key))).collect(),
        unused: unused.into_iter().map(Into::into).collect(),
    };
    texts.extend([(OUTLINE, outline_md), (REFERENCES, refs_md)].into_iter().filter_map(|(file, md)| Some((file.to_string(), md?))));
    Reading { cited, absent, outline, texts }
}

/// 一段文字里要换掉的：引用换成编号，占位符填值。按位置排好，互不重叠
fn swaps(
    md: &str, range: Range<usize>, fills: &[Fill], file: &str, bib: &mut Bibliography<'_>, problems: &mut Vec<Problem>,
) -> Vec<(Range<usize>, Replacement)> {
    let mut out = Vec::new();
    bib.scan(md, range.clone(), file, problems, |span, cite| out.push((span, Replacement::Citation(cite))));
    let first = fills.partition_point(|fill| fill.range.start < range.start);
    for fill in fills[first..].iter().take_while(|fill| fill.range.end <= range.end) {
        // 填出来的末尾是中文（单位）：后面引用前的空格照中文的规矩不要（`Bibliography::scan` 看到的还是花括号）
        if !fill.escaped && fill.text.chars().next_back().is_some_and(|c| !c.is_ascii())
            && let Some((span, _)) = out.iter_mut().find(|(span, _)| {
                span.start > fill.range.end && md[fill.range.end..span.start].bytes().all(|b| b == b' ')
            })
        {
            span.start = fill.range.end;
        }
        out.push((fill.range.clone(), Replacement::Text(fill.text.clone())));
    }
    out.sort_by_key(|(span, _)| span.start);
    out
}

/// 图题里连着的一段字：双链退回，引用换成编号，占位符填值
fn caption(
    md: &str, range: Range<usize>, seg: &Seg, fills: &[Fill], file: &str, bib: &mut Bibliography<'_>,
    problems: &mut Vec<Problem>,
) -> String {
    if md[range.clone()].contains("[[") {
        problems.push(Problem::new(file, line_at(md, range.start), "link",
            "双链 [[…]] 在 Word 里不显示，改成文字或 [@key] 引用。"));
    }
    let mut alt = String::new();
    let mut last = 0;
    for (span, swap) in swaps(md, range, fills, file, bib, problems) {
        let hole = seg.within(span);
        alt.push_str(&seg.text[last..hole.start]);
        if let Replacement::Citation(text) | Replacement::Text(text) = &swap {
            alt.push_str(text);
        }
        last = hole.end;
    }
    alt.push_str(&seg.text[last..]);
    alt
}

fn html_problem(md: &str, at: usize, html: &str, file: &str, problems: &mut Vec<Problem>) {
    let tag = html.trim().to_ascii_lowercase().replace(' ', "");
    if matches!(tag.as_str(), "<br>" | "<br/>") {
        return;
    }
    let shown: String = html.trim().lines().next().unwrap_or_default().chars().take(30).collect();
    problems.push(Problem::new(file, line_at(md, at), "layout",
        format!("HTML「{shown}」在 Word 里会原样显示成字，改成 Markdown 或删掉。")));
}

enum Replacement {
    Picture(Block),
    Citation(String),
    /// 占位符填出来的字，原样写进 Word，不再当 Markdown 解析
    Text(String),
}

#[allow(clippy::too_many_arguments)]
fn chapter(
    masked: &Masked<'_>, events: &[(Event<'_>, Range<usize>)], fills: &[Fill],
    file: &str, root: &Path, bib: &mut Bibliography<'_>,
    mut media: Option<&mut BTreeMap<String, Vec<u8>>>, sup: bool, lang: engine_word::lang::Lang, problems: &mut Vec<Problem>,
) -> (Vec<Block>, Vec<String>) {
    let md = masked.text.as_ref();
    let raw = |text: &str| masked.restore(text, false).unwrap_or_else(|| text.into());
    dropped(masked, events, file, problems);
    let mut edits = Vec::new();
    let (mut previous, mut depth, mut i) = (0, 0, 0);
    while let Some((event, span)) = events.get(i) {
        match event {
            Event::Start(Tag::CodeBlock(_)) => {
                while !matches!(events[i].0, Event::End(TagEnd::CodeBlock)) {
                    i += 1;
                }
                i += 1;
                continue;
            }
            Event::Start(Tag::Heading { level, .. }) if depth == 0 => {
                let level = *level as u8;
                if level > previous + 1 {
                    let title = events[i + 1..].iter().take_while(|(event, _)| !matches!(event, Event::End(TagEnd::Heading(_))))
                        .filter_map(|(event, _)| match event {
                            Event::Text(t) | Event::Code(t) | Event::InlineMath(t) => Some(t.as_ref()),
                            _ => None,
                        }).collect::<String>();
                    problems.push(Problem::new(file, line_at(md, span.start), "heading",
                        format!("标题「{}」从 {previous} 级跳到 {level} 级。", raw(&title))));
                }
                previous = level;
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                let start = i;
                let mut alt = String::new();
                // 图题里相邻的文字连成一段原文再查双链、给引用编号（方括号可能单独成事件）
                let mut run: Option<(Range<usize>, Seg)> = None;
                i += 1;
                let mut nesting = 1;
                while nesting > 0 {
                    let (event, at) = &events[i];
                    match (event, &mut run) {
                        (Event::Text(t), Some((range, seg))) if range.end == at.start => {
                            range.end = at.end;
                            seg.text_at(t, at, md);
                        }
                        _ => {
                            if let Some((range, seg)) = run.take() {
                                alt.push_str(&caption(md, range, &seg, fills, file, bib, problems));
                            }
                            match event {
                                Event::Start(Tag::Image { .. }) => nesting += 1,
                                Event::End(TagEnd::Image) => nesting -= 1,
                                Event::Text(t) => {
                                    let mut seg = Seg::default();
                                    seg.text_at(t, at, md);
                                    run = Some((at.clone(), seg));
                                }
                                Event::Code(t) => alt.push_str(&raw(t)),
                                Event::SoftBreak | Event::HardBreak => alt.push(' '),
                                _ => {}
                            }
                        }
                    }
                    i += 1;
                }
                let alone = depth == 1 && start > 0 && matches!(events[start - 1].0, Event::Start(Tag::Paragraph))
                    && matches!(events.get(i), Some((Event::End(TagEnd::Paragraph), _)));
                let line = line_at(md, span.start);
                if !alone {
                    problems.push(Problem::new(file, line, "image", "图片要单独成段。"));
                }
                // 只认引用的不读图
                let Some(media) = media.as_deref_mut() else { continue };
                match picture(root, &raw(dest_url), alt.trim(), media) {
                    Ok(block) if alone => edits.push((span.clone(), Replacement::Picture(block))),
                    Ok(_) => {}
                    Err(message) => problems.push(Problem::new(file, line, "image", message)),
                }
                continue;
            }
            // HTML 在 Word 里会原样排成字（`<br>` 除外）：退回
            Event::Start(Tag::HtmlBlock) => {
                let mut html = String::new();
                while !matches!(events[i].0, Event::End(TagEnd::HtmlBlock)) {
                    if let Event::Html(t) = &events[i].0 {
                        html.push_str(t);
                    }
                    i += 1;
                }
                i += 1;
                html_problem(md, span.start, &raw(&html), file, problems);
                continue;
            }
            Event::InlineHtml(html) => html_problem(md, span.start, &raw(html), file, problems),
            Event::End(_) => depth -= 1,
            Event::Text(_) => {
                let mut range = span.clone();
                i += 1;
                // 方括号可能单独成事件，合起相邻的原文字再找引用。
                while let Some((Event::Text(_), next)) = events.get(i).filter(|(_, next)| next.start == range.end) {
                    range.end = next.end;
                    i += 1;
                }
                if md[range.clone()].contains("[[") {
                    problems.push(Problem::new(file, line_at(md, range.start), "link",
                        "双链 [[…]] 在 Word 里不显示，改成文字或 [@key] 引用。"));
                }
                edits.extend(swaps(md, range, fills, file, bib, problems));
                continue;
            }
            _ => {}
        }
        if matches!(event, Event::Start(_)) {
            depth += 1;
        }
        i += 1;
    }

    // 前面有反斜杠的占位符照原样写成字，那个反斜杠不要
    for fill in fills.iter().filter(|fill| fill.escaped) {
        if let Some((span, _)) = edits.iter_mut().find(|(span, _)| *span == fill.range) {
            span.start -= 1;
        }
    }

    let mut marker = "\u{e000}".to_string();
    while md.contains(&marker) {
        marker.push('\u{e000}');
    }
    let mut source = String::new();
    let mut last = 0;
    for (idx, (span, _)) in edits.iter().enumerate() {
        source.push_str(&md[last..span.start]);
        source.push_str(&format!("{marker}{idx}\u{e001}"));
        last = span.end;
    }
    source.push_str(&md[last..]);
    let (mut doc, warnings) = neutral::from_markdown_in(&source, &[], lang);
    for block in &mut doc.blocks {
        match block {
            Block::Para { inlines, .. } => {
                if let [Inline::Text { text, .. }] = inlines.as_slice()
                    && let Some(idx) = text.strip_prefix(&marker).and_then(|s| s.strip_suffix('\u{e001}')).and_then(|s| s.parse::<usize>().ok())
                    && let Some((_, Replacement::Picture(picture))) = edits.get(idx)
                {
                    *block = picture.clone();
                } else {
                    replace_citations(inlines, &marker, &edits, sup);
                }
            }
            Block::Heading { inlines, .. } | Block::Quote { inlines, .. } | Block::Note { inlines } => {
                replace_citations(inlines, &marker, &edits, sup);
            }
            Block::List { items, .. } => {
                for item in items {
                    replace_citations(&mut item.inlines, &marker, &edits, sup);
                }
            }
            Block::Table { head, rows } => {
                for cell in head.iter_mut().flatten().chain(rows.iter_mut().flat_map(|row| &mut row.cells)) {
                    replace_citations(cell, &marker, &edits, sup);
                }
            }
            _ => {}
        }
    }
    unmask(&mut doc.blocks, masked);
    (doc.blocks, warnings.iter().map(|w| raw(w)).collect())
}

/// 代码、公式、链接地址里的占位符换回原样
fn unmask(blocks: &mut [Block], masked: &Masked<'_>) {
    fn text(s: &mut String, masked: &Masked<'_>, table: bool) {
        if let Some(raw) = masked.restore(s, table) {
            *s = raw;
        }
    }
    fn walk(inlines: &mut [Inline], masked: &Masked<'_>, table: bool) {
        for inline in inlines {
            match inline {
                Inline::Text { text: s, .. } | Inline::Math { latex: s } => text(s, masked, table),
                Inline::Link { url, inlines } => {
                    // 地址里的 `\|` 按 Markdown 的转义就是竖线
                    text(url, masked, true);
                    walk(inlines, masked, table);
                }
                Inline::Ref { inlines, .. } | Inline::Footnote { inlines } => walk(inlines, masked, table),
                _ => {}
            }
        }
    }
    for block in blocks {
        match block {
            Block::Heading { inlines, .. } | Block::Para { inlines, .. } | Block::Quote { inlines, .. }
            | Block::Note { inlines } => walk(inlines, masked, false),
            Block::List { items, .. } => for item in items {
                walk(&mut item.inlines, masked, false);
            },
            Block::Table { head, rows } => {
                for cell in head.iter_mut().flatten().chain(rows.iter_mut().flat_map(|row| &mut row.cells)) {
                    walk(cell, masked, true);
                }
            }
            Block::Code { lines, .. } => for line in lines {
                text(line, masked, false);
            },
            Block::Math { latex, .. } => text(latex, masked, false),
            _ => {}
        }
    }
}

/// 一章里插的图，路径是 [`picture`] 存进 `media` 的那种写法
pub(super) fn pictures(md: &str) -> Vec<String> {
    let masked = Masked::new(md);
    events(&masked.text).into_iter().filter_map(|(event, _)| match event {
        Event::Start(Tag::Image { dest_url, .. }) => Some(percent_decode(&masked.restore(&dest_url, false).unwrap_or_else(|| dest_url.to_string()))),
        _ => None,
    }).collect()
}

fn picture(root: &Path, dest: &str, caption: &str, media: &mut BTreeMap<String, Vec<u8>>) -> Result<Block, &'static str> {
    if dest == "\0" {
        return Err("图片引用找不到定义。");
    }
    let src = percent_decode(dest);
    let path = local_path(root, &src)?;
    let bytes = match media.entry(src.clone()) {
        std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
        std::collections::btree_map::Entry::Vacant(entry) => {
            let bytes = fs::read(path).map_err(|_| "读不了图片。")?;
            let ext = images::image_ext(&bytes).ok_or("图片须为 PNG、JPEG 或 GIF。")?;
            if images::probe(&bytes).pixels.is_none() {
                return Err("读不出图片像素。");
            }
            let decoded = if ext == "png" {
                tauri::image::Image::from_bytes(&bytes).is_ok()
            } else {
                decode_picture(&bytes)
            };
            if !decoded {
                return Err("图片数据不完整或无法解码。");
            }
            entry.insert(bytes)
        }
    };
    let probe = images::probe(bytes);
    let (w, h) = probe.pixels.ok_or("读不出图片像素。")?;
    let (dpi_x, dpi_y) = probe.dpi.unwrap_or((96.0, 96.0));
    let (w, h) = (f64::from(w) * 72.0 / dpi_x, f64::from(h) * 72.0 / dpi_y);
    let scale = (425.0 / w).min(1.0);
    Ok(Block::Picture {
        src, width_pt: w * scale, height_pt: h * scale,
        caption: (!caption.is_empty()).then(|| caption.into()),
        alt: None,
    })
}

#[cfg(target_os = "macos")]
fn decode_picture(bytes: &[u8]) -> bool {
    use std::ffi::c_void;
    use std::ptr::null;
    type Cf = *const c_void;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFDataCreate(allocator: Cf, bytes: *const u8, len: isize) -> Cf;
        fn CFRelease(value: Cf);
    }
    #[link(name = "ImageIO", kind = "framework")]
    unsafe extern "C" {
        fn CGImageSourceCreateWithData(data: Cf, options: Cf) -> Cf;
        fn CGImageSourceGetStatus(source: Cf) -> i32;
        fn CGImageSourceGetCount(source: Cf) -> usize;
        fn CGImageSourceCreateImageAtIndex(source: Cf, index: usize, options: Cf) -> Cf;
        fn CGImageSourceGetStatusAtIndex(source: Cf, index: usize) -> i32;
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGImageGetDataProvider(image: Cf) -> Cf;
        fn CGDataProviderCopyData(provider: Cf) -> Cf;
    }

    // CoreFoundation 复制输入。Create/Copy 交回的对象由本函数释放。
    unsafe {
        let data = CFDataCreate(null(), bytes.as_ptr(), bytes.len() as isize);
        if data.is_null() {
            return false;
        }
        let source = CGImageSourceCreateWithData(data, null());
        CFRelease(data);
        if source.is_null() {
            return false;
        }
        let count = CGImageSourceGetCount(source);
        let decoded = count > 0 && CGImageSourceGetStatus(source) == 0 && (0..count).all(|i| {
            let image = CGImageSourceCreateImageAtIndex(source, i, null());
            if image.is_null() {
                return false;
            }
            let provider = CGImageGetDataProvider(image);
            let pixels = if provider.is_null() { null() } else { CGDataProviderCopyData(provider) };
            CFRelease(image);
            if pixels.is_null() {
                return false;
            }
            CFRelease(pixels);
            CGImageSourceGetStatusAtIndex(source, i) == 0
        });
        CFRelease(source);
        decoded
    }
}

#[cfg(not(target_os = "macos"))]
fn decode_picture(bytes: &[u8]) -> bool {
    tauri::image::Image::from_bytes(bytes).is_ok()
}

fn replace_citations(inlines: &mut Vec<Inline>, marker: &str, edits: &[(Range<usize>, Replacement)], sup: bool) {
    let mut output = Vec::new();
    for mut inline in std::mem::take(inlines) {
        match &mut inline {
            Inline::Text { text, .. } if text.contains(marker) => {
                let text = std::mem::take(text);
                let mut parts = text.split(marker);
                let mut pieces = vec![(parts.next().unwrap_or_default().to_string(), false)];
                for part in parts {
                    if let Some((key, rest)) = part.split_once('\u{e001}')
                        && let Some((_, swap @ (Replacement::Citation(put) | Replacement::Text(put)))) = key.parse::<usize>().ok().and_then(|idx| edits.get(idx))
                    {
                        pieces.push((put.clone(), matches!(swap, Replacement::Citation(_))));
                        pieces.push((rest.into(), false));
                    } else {
                        pieces.push((format!("{marker}{part}"), false));
                    }
                }
                for (piece, is_cite) in pieces.into_iter().filter(|(piece, _)| !piece.is_empty()) {
                    let mut run = inline.clone();
                    if let Inline::Text { text, sup: upper, .. } = &mut run {
                        *text = piece;
                        *upper |= is_cite && sup;
                    }
                    output.push(run);
                }
                continue;
            }
            Inline::Link { inlines, .. } | Inline::Ref { inlines, .. } | Inline::Footnote { inlines } => {
                replace_citations(inlines, marker, edits, sup);
            }
            _ => {}
        }
        output.push(inline);
    }
    *inlines = output;
}
