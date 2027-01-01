use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::LazyLock;

use engine_word::neutral::{self, Block, Inline};
use pulldown_cmark::{Event, Tag, TagEnd};
use regex::Regex;

use super::Problem;
use super::layout::{REFERENCES, events, line_at};

/// 一处引用：`[@a]`、`[@a; @b, 12]`
pub(super) static CITE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[@[^\]\r\n]+\]").unwrap());

fn valid_key(key: &str) -> bool {
    !key.is_empty() && !key.contains(|c: char| c.is_whitespace() || matches!(c, ';' | ',' | ']'))
}

/// 方括号里的几处引用：（键, 页码那半截）；写法不对是 `None`
pub(super) fn keys(source: &str) -> Option<Vec<(&str, Option<&str>)>> {
    let mut from = 0;
    let ends = source.match_indices(';').filter_map(|(end, _)| {
        source[end + 1..].trim_start().starts_with('@').then_some(end)
    }).chain(std::iter::once(source.len()));
    ends.map(|end| {
        let part = source[from..end].trim_start().strip_prefix('@')?;
        from = end + 1;
        let (key, locator) = part.split_once(',').map_or((part, None), |(key, loc)| (key, Some(loc.trim_start())));
        let key = key.trim_end();
        valid_key(key).then_some((key, locator))
    }).collect()
}

/// 一处引用，键在参考文献.md 里没有
#[derive(Debug)]
pub(super) struct Absent {
    pub(super) key: String,
    pub(super) file: String,
    pub(super) line: usize,
}

impl Absent {
    /// 这条问题说的就是它
    pub(super) fn is(&self, problem: &Problem) -> bool {
        problem.file == self.file && problem.line == self.line && problem.message.ends_with(&format!("引用「{}」。", self.key))
    }
}

#[derive(Default)]
pub(super) struct Bibliography<'a> {
    pub(super) entries: Vec<(&'a str, &'a str)>,
    numbers: BTreeMap<&'a str, usize>,
    cited: usize,
    pub(super) count: usize,
    missing: bool,
    /// 正文引了、没有著录的
    pub(super) absent: Vec<Absent>,
}

impl<'a> Bibliography<'a> {
    pub(super) fn read(md: Option<&'a str>, problems: &mut Vec<Problem>) -> Self {
        let mut bib = Self { missing: md.is_none(), ..Default::default() };
        let Some(md) = md else { return bib };
        let events = events(md);
        // 有段落或列表项、却一条都没认出来（写成了普通编号列表）：退回，不悄悄排出一份没有参考文献的 Word
        let mut content = None;
        for (i, (event, span)) in events.iter().enumerate() {
            if matches!(event, Event::Start(Tag::Image { .. })) {
                problems.push(Problem::new(REFERENCES, line_at(md, span.start), "image", "参考文献用著录文字，不插图片。"));
            }
            if matches!(event, Event::Start(Tag::Paragraph | Tag::Item)) {
                content.get_or_insert(span.start);
            }
            let Some((Event::Text(_), first)) = events.get(i + 1) else { continue };
            let end = match event {
                Event::Start(Tag::Paragraph) => span.end,
                Event::Start(Tag::Item) => {
                    // 紧凑列表的第一段没有 Paragraph 事件。
                    events[i + 1..].iter().find(|(event, _)| matches!(event,
                        Event::End(TagEnd::Item) | Event::Start(
                            Tag::List(_) | Tag::BlockQuote(_) | Tag::CodeBlock(_) | Tag::Paragraph
                            | Tag::Heading { .. } | Tag::Table(_) | Tag::HtmlBlock
                            | Tag::FootnoteDefinition(_)
                        ) | Event::Rule
                    )).map_or(span.end, |(event, stop)| {
                        if matches!(event, Event::End(TagEnd::Item)) { stop.end } else { stop.start }
                    })
                }
                _ => continue,
            };
            let Some((key, entry)) = md[first.start..end].strip_prefix("[@").and_then(|s| s.split_once(']')) else { continue };
            if !valid_key(key) {
                problems.push(Problem::new(REFERENCES, line_at(md, first.start), "cite",
                    format!("参考文献键「{key}」写法不对：键里不能有空格、逗号、分号。")));
                continue;
            }
            let entry = entry.trim();
            if entry.contains("[[") {
                problems.push(Problem::new(REFERENCES, line_at(md, first.start), "link",
                    "双链 [[…]] 在 Word 里不显示，改成文字。"));
            }
            if entry.is_empty() {
                problems.push(Problem::new(REFERENCES, line_at(md, first.start), "cite",
                    format!("参考文献「{key}」缺少著录文字。")));
            }
            if bib.numbers.insert(key, 0).is_some() {
                problems.push(Problem::new(REFERENCES, line_at(md, first.start), "cite",
                    format!("参考文献键「{key}」重复。")));
            } else {
                bib.entries.push((key, entry));
            }
        }
        if let Some(start) = content.filter(|_| bib.numbers.is_empty()) {
            problems.push(Problem::new(REFERENCES, line_at(md, start), "cite",
                "参考文献一条也没认出来：每条要以 [@key] 开头。"));
        }
        bib
    }

    pub(super) fn scan(
        &mut self, md: &str, range: Range<usize>, file: &str, problems: &mut Vec<Problem>,
        mut replace: impl FnMut(Range<usize>, String),
    ) {
        for found in CITE.find_iter(&md[range.clone()]) {
            let start = range.start + found.start();
            let slashes = md.as_bytes()[..start].iter().rev().take_while(|&&b| b == b'\\').count();
            if slashes % 2 != 0 {
                continue;
            }
            let Some(keys) = keys(&found.as_str()[1..found.len() - 1]) else {
                problems.push(Problem::new(file, line_at(md, start), "cite", format!(
                    "引用「{}」写法不对：每个键以 @ 开头、键里不带空格，几处合引用「; @」隔开。", found.as_str(),
                )));
                continue;
            };
            let line = line_at(md, start);
            let mut numbered = Vec::new();
            for (key, locator) in keys {
                if let Some(n) = self.numbers.get_mut(key) {
                    if *n == 0 {
                        self.cited += 1;
                        *n = self.cited;
                    }
                    numbered.push((*n, locator));
                } else {
                    let message = if self.missing {
                        format!("缺少参考文献.md，无法查到引用「{key}」。")
                    } else {
                        format!("参考文献里找不到引用「{key}」。")
                    };
                    problems.push(Problem::new(file, line, "cite", message));
                    self.absent.push(Absent { key: key.into(), file: file.into(), line });
                }
            }
            self.count += 1;
            // 中文后面写引用时顺手空的一格不要（「设计 [@a]」排成「设计[1]」）；西文后面的空格留着
            let before = md[range.start..start].trim_end_matches(' ');
            let from = if before.chars().next_back().is_some_and(|c| !c.is_ascii()) {
                range.start + before.len()
            } else {
                start
            };
            replace(from..range.start + found.end(), render(&numbered));
        }
    }

    /// 引用过的（键, 著录文字），按引用先后；没引用的只给键
    pub(super) fn split(self) -> (Vec<(&'a str, &'a str)>, Vec<&'a str>) {
        let (mut cited, unused): (Vec<_>, Vec<_>) = self.entries.into_iter().partition(|(key, _)| self.numbers[key] > 0);
        cited.sort_by_key(|(key, _)| self.numbers[key]);
        (cited, unused.into_iter().map(|(key, _)| key).collect())
    }

    pub(super) fn finish(self, lang: engine_word::lang::Lang, warnings: &mut Vec<String>) -> (Vec<Block>, Vec<String>) {
        let mut blocks = Vec::new();
        let mut notices = Vec::new();
        if self.entries.is_empty() {
            return (blocks, notices);
        }
        let title = if lang == engine_word::lang::Lang::En { "References" } else { "参考文献" };
        blocks.push(Block::Heading { level: 1, inlines: vec![Inline::text(title)], bookmark: None });
        let mut entries = self.entries;
        entries.sort_by_key(|(key, _)| match self.numbers[key] {
            0 => usize::MAX,
            n => n,
        });
        for (i, (key, entry)) in entries.into_iter().enumerate() {
            if self.numbers[key] == 0 {
                notices.push(format!("参考文献「{key}」未被引用。"));
            }
            let prefix = format!("[{}] ", i + 1);
            let (doc, notes) = neutral::from_markdown_in(&format!("{prefix}{entry}"), &[], lang);
            warnings.extend(notes.into_iter().map(|note| format!("{REFERENCES}：{note}")));
            blocks.extend(doc.blocks);
        }
        (blocks, notices)
    }
}

fn render(items: &[(usize, Option<&str>)]) -> String {
    let mut out = String::new();
    let mut nums = Vec::new();
    for &(n, locator) in items {
        if let Some(locator) = locator {
            append_numbers(&mut out, &mut nums);
            out.push_str(&format!("[{n}]{locator}"));
        } else {
            nums.push(n);
        }
    }
    append_numbers(&mut out, &mut nums);
    out
}

fn append_numbers(out: &mut String, nums: &mut Vec<usize>) {
    if nums.is_empty() {
        return;
    }
    nums.sort_unstable();
    nums.dedup();
    let mut parts = Vec::new();
    for run in nums.chunk_by(|a, b| *b == *a + 1) {
        if run.len() >= 3 {
            parts.push(format!("{}-{}", run[0], run[run.len() - 1]));
        } else {
            parts.extend(run.iter().map(usize::to_string));
        }
    }
    out.push_str(&format!("[{}]", parts.join(",")));
    nums.clear();
}
