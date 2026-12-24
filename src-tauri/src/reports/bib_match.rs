//! 一段著录是文献库里的哪一条。先筛候选（DOI 相同的；键指到的；题名在著录里的），再逐条核：
//! 题名要整个对上，题名前面只能是这一条的作者和年份——别人的名字、别的题名、「In 某书」都会让它不成立，
//! 所以刊名、所在的书、换了人的键都混不进来。核不下来就交回原因，不猜。

use std::ops::Range;
use std::sync::LazyLock;

use pulldown_cmark::{Event, Tag};
use regex::Regex;
use rusqlite::Connection;

use crate::bibtex::{Keys, Name, Row, ascii, bracket, unbracketed};
use crate::import::commands::percent_decode;
use crate::text::{halfwidth, is_han, normalize_doi, title_norm};

use super::layout;

/// 著录文字去掉 Markdown 记号
pub(super) fn plain(entry: &str) -> String {
    let mut out = String::new();
    for (event, _) in layout::events(entry) {
        match event {
            Event::Text(t) | Event::Code(t) | Event::InlineMath(t) => out.push_str(&t),
            Event::SoftBreak | Event::HardBreak => out.push(' '),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 著录里写的 DOI，小写。认 doi.org 的链接（解百分号编码）和直接写出来的；别家网址里带的不算，后面常接着别的路径。
/// 不用入库认 PDF 首页的 `find_doi`：那个要在杂乱的正文里宁短勿长，会切断带尖括号的老 DOI
fn doi_in(entry: &str) -> Option<String> {
    static BARE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)(\S*?)\b(10\.\d{4,9}/[^\s"“”，。；（）、》」]+)"#).unwrap());
    let mut text = String::new();
    for (event, _) in layout::events(entry) {
        match event {
            Event::Start(Tag::Link { dest_url, .. }) => {
                if let Some(doi) = normalize_doi(&percent_decode(&dest_url)) {
                    return Some(doi.to_lowercase());
                }
            }
            // `<AID…>` 这种会被当成标签
            Event::Text(t) | Event::Code(t) | Event::InlineHtml(t) => text.push_str(&t),
            Event::SoftBreak | Event::HardBreak => text.push(' '),
            _ => {}
        }
    }
    BARE.captures_iter(&text).find_map(|m| {
        let linked = m[1].contains("://");
        if linked && !m[1].to_ascii_lowercase().ends_with("doi.org/") {
            return None;
        }
        let mut doi = if linked { percent_decode(&m[2]) } else { m[2].to_string() };
        // 句末的标点、配不上对的收尾括号去掉
        while let Some(last) = doi.chars().next_back() {
            let open = match last { ')' => '(', ']' => '[', '}' => '{', '>' => '<', _ => last };
            let loose = open != last && doi.matches(open).count() < doi.matches(last).count();
            if !loose && !matches!(last, '.' | ',' | ';' | ':' | '\'') {
                break;
            }
            doi.pop();
        }
        Some(doi.to_lowercase())
    })
}

struct Item {
    title: String,
    norm: String,
}

pub(super) struct Library {
    keys: Keys,
    /// 和 `keys.rows` 一一对应
    items: Vec<Item>,
}

/// 用哪一条，和要提醒的；或者为什么对不上
type Found = Result<(i64, Vec<String>), String>;

impl Library {
    pub(super) fn load(c: &Connection) -> Result<Self, String> {
        let keys = Keys::load(c)?;
        let items = keys.rows.iter().map(|r| {
            let title = crate::text::html_to_text(r.title.as_deref().unwrap_or_default());
            Item { norm: title_norm(&title), title }
        }).collect();
        Ok(Library { keys, items })
    }

    pub(super) fn find(&self, key: &str, entry: &str) -> Found {
        let rows = &self.keys.rows;
        let reference = Reference::new(&plain(entry));
        let doi = doi_in(entry);
        let by_key = self.keys.find(key);
        // 进了回收站的只认键指到的，和并进别处的
        let usable = |at: usize| by_key.contains(&at) || !rows[self.keys.standing(at)].trashed;

        if let Some(doi) = &doi {
            let same = (0..rows.len()).filter(|at| rows[*at].doi.as_ref() == Some(doi) && usable(*at));
            let judged: Vec<(usize, Result<Vec<String>, ()>)> = same.map(|at| (at, self.agrees(&reference, at))).collect();
            let best = judged.iter().min_by_key(|(at, agrees)| (agrees.as_ref().map_or(usize::MAX, Vec::len), rows[*at].trashed, !by_key.contains(at)));
            match best {
                Some((at, Ok(notes))) => return Ok(self.used(&reference, &by_key, *at, "DOI", notes.clone())),
                Some((at, Err(()))) => return Err(format!("著录的 DOI 是《{}》的，题名、作者却对不上。", self.items[*at].title)),
                None => {}
            }
        }

        // DOI 写的是另一篇的不算
        let other_doi = |at: usize| doi.is_some() && rows[at].doi.is_some();
        let mut fits: Vec<(usize, usize)> = (0..rows.len())
            .filter(|at| usable(*at) && reference.text.contains(&self.items[*at].norm))
            .map(|at| (at, self.keys.standing(at)))
            .filter(|(at, now)| !other_doi(*at) && !other_doi(*now))
            .filter(|(at, _)| match reference.credits(&self.items[*at].norm, &rows[*at]) {
                Some(Credit::Same) => by_key.contains(at) || long_enough(&self.items[*at].norm),
                Some(Credit::Unsaid) => by_key.contains(at),
                None => false,
            })
            .collect();
        // 同一位作者的同名几条：先看年份，再看在不在回收站，再看键
        let narrow = |fits: &mut Vec<(usize, usize)>, keep: &dyn Fn(&(usize, usize)) -> bool| if fits.iter().any(keep) { fits.retain(keep) };
        narrow(&mut fits, &|(_, now)| reference.has_year(&rows[*now]));
        narrow(&mut fits, &|(_, now)| !rows[*now].trashed);
        narrow(&mut fits, &|(at, _)| by_key.contains(at));
        // 几条并成一条的只算一条；键指到的几条照键的先后
        fits.sort_by_key(|(at, _)| by_key.iter().position(|k| k == at));
        let mut seen = std::collections::HashSet::new();
        fits.retain(|(_, now)| seen.insert(*now));
        match fits.as_slice() {
            [] => {}
            [(at, _), rest @ ..] if rest.is_empty() || by_key.contains(at) => {
                let mut notes = Vec::new();
                if let Some(Credit::Unsaid) = reference.credits(&self.items[*at].norm, &rows[*at]) {
                    if rows[*at].people.is_empty() {
                        notes.push("库里这条没有作者，核对一下".into());
                    } else if !reference.mentions(&rows[*at]) {
                        notes.push("著录里没找到库里写的作者".into());
                    }
                }
                return Ok(self.used(&reference, &by_key, *at, "题名", notes.into_iter().chain(doi.map(|_| "库里这条没有 DOI".into())).collect()));
            }
            many => {
                let ids: Vec<String> = many.iter().map(|(_, now)| rows[*now].id.to_string()).collect();
                return Err(format!("库里有 {} 条题名相同（编号 {}），分不出是哪条。", many.len(), ids.join("、")));
            }
        }
        // 键指到的那条题名只差一两个字、作者年份都对：多半是抄错
        if let Some(at) = by_key.iter().find(|at| !other_doi(**at) && rows[**at].year.is_none_or(|_| reference.has_year(&rows[**at])) && reference.slipped(&self.items[**at].norm, &rows[**at])) {
            return Ok(self.used(&reference, &by_key, *at, "题名", vec![self.unlike(*at)]));
        }
        Err(by_key.first().map_or("文献库里没有。".into(), |at| format!("键对上的是《{}》，作者、题名和著录不是同一篇，库里也没有别的对得上。", self.items[*at].title)))
    }

    fn unlike(&self, at: usize) -> String {
        format!("题名和库里的《{}》不完全一样，核对一下", self.items[at].title)
    }

    /// DOI 相同的这条，题名、作者也说得通吗：交回要提醒的；明显是另一篇是 `Err`
    fn agrees(&self, reference: &Reference, at: usize) -> Result<Vec<String>, ()> {
        let (norm, row) = (&self.items[at].norm, &self.keys.rows[at]);
        if reference.credits(norm, row).is_some() {
            Ok(Vec::new())
        } else if long_enough(norm) && reference.places(norm).next().is_some() {
            Ok(vec!["作者和库里的对不全，核对一下".into()])
        } else if reference.shortened(norm, row) || reference.slipped(norm, row) {
            Ok(vec![self.unlike(at)])
        } else {
            Err(())
        }
    }

    /// 定了用 `at`（并掉的换成留下的那条），把站主该知道的写出来
    fn used(&self, reference: &Reference, by_key: &[usize], at: usize, by: &str, mut notes: Vec<String>) -> (i64, Vec<String>) {
        let now = self.keys.standing(at);
        let (row, title) = (&self.keys.rows[now], &self.items[now].title);
        if now != at {
            notes.insert(0, format!("《{}》已经合并进编号 {} 的《{title}》，用的是后者", self.items[at].title, row.id));
        } else if let Some(first) = by_key.first().filter(|_| !by_key.contains(&at)) {
            notes.insert(0, format!("键对上的是《{}》（编号 {}），照{by}用了编号 {} 的《{title}》", self.items[*first].title, self.keys.rows[*first].id, row.id));
        }
        if let Some(year) = row.year.filter(|_| !reference.has_year(row)) {
            notes.push(format!("库里的年份是 {year}，和著录不同"));
        }
        if row.trashed {
            notes.push("条目在回收站里".into());
        }
        (row.id, notes)
    }
}

/// 太短的题名（「信任」「Trust」）在别的著录里也常见，没有键指着就不认
fn long_enough(norm: &str) -> bool {
    if norm.chars().any(is_han) { norm.chars().filter(|c| is_han(*c)).count() >= 4 } else { norm.split(' ').count() >= 2 && norm.len() >= 8 }
}

struct Token {
    /// 在原文、在 `Reference::text` 里的字节
    raw: Range<usize>,
    text: Range<usize>,
    /// 在括号里：年份、国别、（编）
    aside: bool,
}

/// 一段著录：归一成和 `title_norm` 一样的字，另记住每个词在原文哪里
struct Reference {
    raw: String,
    text: String,
    tokens: Vec<Token>,
    /// GB/T 7714 的文献类型标记（`[J]`、`[M/OL]`）在原文哪里、是什么：题名到它为止
    marker: Option<(usize, String)>,
}

/// 题名对上以后，著录写的作者
enum Credit {
    /// 就是这一条的（两边都没有作者也算）
    Same,
    /// 题名前面没写，或者库里没写
    Unsaid,
}

impl Reference {
    fn new(raw: &str) -> Self {
        static MARKER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)[\[［【]\s*(DB|CP|EB|DS|CM|[MCNJDRSPGAZ])\s*(?:/\s*(?:OL|CD|MT|DK)\s*)?[\]］】]").unwrap());
        let (mut text, mut tokens, mut depth) = (String::new(), Vec::<Token>::new(), 0);
        let mut open = false;
        for (at, c) in raw.char_indices() {
            depth = bracket(c, depth);
            let c = halfwidth(c);
            if !c.is_alphanumeric() {
                open = false;
                continue;
            }
            if !open {
                if !text.is_empty() {
                    text.push(' ');
                }
                tokens.push(Token { raw: at..at, text: text.len()..text.len(), aside: depth > 0 });
                open = true;
            }
            text.extend(c.to_lowercase());
            let token = tokens.last_mut().unwrap();
            (token.raw.end, token.text.end) = (at + raw[at..].chars().next().map_or(0, char::len_utf8), text.len());
        }
        let marker = MARKER.captures(raw).map(|m| (m.get(0).unwrap().start(), m[1].to_uppercase()));
        Self { raw: raw.into(), text, tokens, marker }
    }

    fn has_year(&self, row: &Row) -> bool {
        row.year.is_some_and(|y| self.raw.contains(&y.to_string()))
    }

    /// 题名整个出现的地方：第几个词起、到第几个词
    fn places<'a>(&'a self, norm: &'a str) -> impl Iterator<Item = (usize, usize)> + 'a {
        self.text.match_indices(norm).filter(|_| !norm.is_empty()).filter_map(|(at, _)| {
            let first = self.tokens.binary_search_by_key(&at, |t| t.text.start).ok()?;
            Some((first, self.tokens.binary_search_by_key(&(at + norm.len()), |t| t.text.end).ok()?))
        })
    }

    /// 题名在著录里、确实是这一篇的题名，作者也没写成别人
    fn credits(&self, norm: &str, row: &Row) -> Option<Credit> {
        let names = Names::new(row);
        self.places(norm).filter(|(from, to)| self.ends(*from, *to)).find_map(|(from, _)| {
            names.lead(self, from).or_else(|| (names.words.is_empty() && self.one_part(from)).then_some(Credit::Unsaid))
        })
    }

    /// 第 `from` 个词前面只有一段（署名）：有两段的，前一篇的题名多半夹在中间
    fn one_part(&self, from: usize) -> bool {
        let before: Vec<&Token> = self.tokens[..from].iter().filter(|t| !t.aside).collect();
        before.windows(2).all(|w| {
            let gap = &self.raw[w[0].raw.end..w[1].raw.start];
            !gap.contains(['。', '：', ':', '《', '"', '“', '?', '!', '？', '！', '(', '（']) && (!gap.contains('.') || gap.contains([',', '，', ';', '&']) || w[1].raw.len() == 1)
        })
    }

    /// 著录里有没有提到第一作者
    fn mentions(&self, row: &Row) -> bool {
        Names::new(row).signed(&self.tokens.iter().map(|t| &self.text[t.text.clone()]).collect::<Vec<_>>())
    }

    /// 从第 `from` 个词起的题名，到第 `to` 个词是不是写完了：后面还有副题、没断开的字都不算
    fn ends(&self, from: usize, to: usize) -> bool {
        let end = self.tokens[to].raw.end;
        if let Some((marker, kind)) = &self.marker {
            // 标准号、专利号写在题名和标记之间
            let code = |s: &str| matches!(kind.as_str(), "S" | "P") && s.contains(|c: char| c.is_ascii_digit()) && !s.contains(|c: char| is_han(c) || c.is_lowercase());
            return self.raw.get(end..*marker).is_some_and(|rest| !rest.contains(char::is_alphanumeric) || code(rest));
        }
        let mut rest = self.raw[end..].chars().map(halfwidth).peekable();
        let (mut quoted, mut spaced) = (false, false);
        while let Some(c) = rest.next() {
            match c {
                '》' => (quoted, spaced) = (true, false),
                '"' | '”' | '\'' | '’' | '」' | '』' => spaced = false,
                // 「2.0」
                '.' => return !rest.peek().is_some_and(char::is_ascii_digit),
                '。' | '?' | '!' | ';' | '/' | '(' | '[' | '〔' | '【' => return true,
                // 逗号隔开的写法，题名前面也是逗号或引号；「题名, 2019」也行
                ',' => return quoted || self.raw[..self.tokens[from].raw.start].trim_end().ends_with([',', '，', '"', '“', '「', '『'])
                    || rest.find(|c| !c.is_whitespace()).is_some_and(|c| c.is_ascii_digit()),
                c if c.is_whitespace() => spaced = true,
                c => return quoted && spaced && c.is_alphanumeric(),
            }
        }
        true
    }

    /// 著录里能当题名的各段：前面是这一条的作者，后面断得开
    fn titles<'a>(&'a self, row: &Row) -> Vec<&'a str> {
        let names = Names::new(row);
        let starts = (0..self.tokens.len()).filter(|from| matches!(names.lead(self, *from), Some(Credit::Same)));
        starts.flat_map(|from| (from..self.tokens.len()).filter(move |to| self.ends(from, *to)).map(move |to| (from, to)))
            .map(|(from, to)| &self.text[self.tokens[from].text.start..self.tokens[to].text.end]).collect()
    }

    /// 只写了主题名，或比库里的多个副题
    fn shortened(&self, norm: &str, row: &Row) -> bool {
        let starts = |long: &str, short: &str| long.strip_prefix(short).is_some_and(|rest| rest.starts_with(' '));
        self.titles(row).into_iter().any(|t| starts(norm, t) || starts(t, norm))
    }

    /// 题名只差一两个字。短的不算（「社会信任」「社会资本」），数字不同的不算（年鉴的年份、第几卷）
    fn slipped(&self, norm: &str, row: &Row) -> bool {
        let letters = |s: &str| s.chars().filter(|c| *c != ' ').collect::<Vec<char>>();
        let digits = |s: &[char]| s.iter().filter(|c| c.is_numeric()).copied().collect::<Vec<char>>();
        let wanted = letters(norm);
        wanted.len() >= 8 && self.titles(row).into_iter().map(letters).any(|t| t.len().abs_diff(wanted.len()) <= 2 && digits(&t) == digits(&wanted) && distance(&t, &wanted) <= 2)
    }
}

/// 编辑距离
fn distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let next = (corner + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            corner = std::mem::replace(&mut row[j + 1], next);
        }
    }
    row[b.len()]
}

/// 库里一条的署名，拆成能和著录逐词对的样子
struct Names {
    /// 中文的整名（姓名连写），长的在前
    whole: Vec<String>,
    /// 姓、名、机构名里的每个词；西文去掉重音
    words: Vec<String>,
    given: Vec<String>,
    /// 第一作者的姓（单栏的是最后一段）；中文的是整名
    first: Vec<String>,
}

/// 西文去掉重音；别的文字原样
fn fold(word: &str) -> String {
    Some(ascii(word)).filter(|a| !a.is_empty() && !word.contains(is_han)).unwrap_or_else(|| word.into())
}

fn words(s: &str) -> Vec<String> {
    title_norm(s).split(' ').filter(|w| !w.is_empty()).map(fold).collect()
}

impl Names {
    fn new(row: &Row) -> Self {
        let parts = |n: &Name| -> (Vec<String>, Vec<String>) {
            let family = n.family.as_deref().map(words).unwrap_or_default();
            if family.is_empty() {
                let literal = n.literal.as_deref().unwrap_or_default();
                let bare = words(&unbracketed(literal));
                return (if bare.is_empty() { words(literal) } else { bare }, Vec::new());
            }
            (family, n.given.as_deref().map(words).unwrap_or_default())
        };
        let mut out = Self { whole: Vec::new(), words: Vec::new(), given: Vec::new(), first: Vec::new() };
        for name in &row.people {
            let (family, given) = parts(name);
            let whole = [family.concat(), given.concat()].concat();
            if whole.contains(is_han) {
                out.whole.push(whole);
            }
            out.words.extend(family.into_iter().chain(given.iter().cloned()));
            out.given.extend(given);
        }
        out.whole.sort_by_key(|w| std::cmp::Reverse(w.len()));
        if let Some(name) = row.first_author() {
            let (family, given) = parts(name);
            out.first = if family.concat().contains(is_han) && !given.is_empty() { vec![[family.concat(), given.concat()].concat()] }
                else if name.family.as_deref().is_some_and(|f| !f.trim().is_empty()) { family }
                else { family.into_iter().next_back().into_iter().collect() };
        }
        out
    }

    /// 这个词是不是署名的一部分
    fn explains(&self, word: &str) -> bool {
        let word = fold(word);
        if self.words.contains(&word) {
            return true;
        }
        if word.contains(is_han) {
            // 「张三等」「张三和李四」「李四主编」
            const AROUND: [&str; 12] = ["主编", "主編", "编著", "編著", "等", "著", "编", "編", "和", "与", "與", "及"];
            let mut rest = word.as_str();
            while !rest.is_empty() {
                let Some(next) = self.whole.iter().map(String::as_str).chain(AROUND).find_map(|w| rest.strip_prefix(w)) else { return false };
                rest = next;
            }
            return true;
        }
        // 名写成首字母（库里常缺中间名：「JA」头一个对上就行），或者一边写全一边写短（Dan、Daniel）
        let initial = |c: char| self.given.iter().any(|g| g.starts_with(c));
        (word.len() <= 2 && word.starts_with(initial)) || (word.len() == 3 && word.chars().all(initial))
            || self.given.iter().any(|g| (g.chars().count() == 1 && word.starts_with(g.as_str())) || (g.len().min(word.len()) >= 3 && (g.starts_with(&word) || word.starts_with(g.as_str()))))
    }

    fn signed(&self, seen: &[&str]) -> bool {
        let folded: Vec<String> = seen.iter().map(|w| fold(w)).collect();
        self.first.iter().all(|w| folded.contains(w) || (w.contains(is_han) && folded.concat().contains(w.as_str())))
    }

    /// 题名从第 `from` 个词起，前面写的是谁；有一个字说不清就是 `None`
    fn lead(&self, reference: &Reference, from: usize) -> Option<Credit> {
        const PLAIN: [&str; 12] = ["and", "et", "al", "ed", "eds", "editor", "editors", "佚名", "anon", "anonymous", "jr", "sr"];
        // 年份（「2021a」）
        let year = |w: &str| w.len() <= 5 && w.trim_end_matches(|c: char| c.is_ascii_lowercase()).len() >= 4 && w.starts_with(|c: char| c.is_ascii_digit());
        let mut seen: Vec<&str> = Vec::new();
        for token in reference.tokens[..from].iter().filter(|t| !t.aside) {
            let word = &reference.text[token.text.clone()];
            // 「Smith, J. A.」里库里没有的中间名：跟在对上的名字后面才算
            let middle = word.len() == 1 && seen.last().is_some_and(|w| w.len() == 1 || self.given.contains(&fold(w)));
            if middle || self.explains(word) {
                seen.push(word);
            } else if !PLAIN.contains(&word) && !year(word) {
                return None;
            }
        }
        if seen.is_empty() {
            return Some(if self.words.is_empty() { Credit::Same } else { Credit::Unsaid });
        }
        self.signed(&seen).then_some(Credit::Same)
    }
}

#[cfg(test)]
pub(super) fn normalized(raw: &str) -> String {
    Reference::new(raw).text
}
