//! 一段著录是文献库里的哪一条。先筛候选（DOI 相同的；键指到的；题名在著录里的），再逐条核：
//! 题名要整个对上，题名前面只能是这一条的作者和年份——别人的名字、别的题名、「In 某书」都会让它不成立，
//! 所以刊名、所在的书、换了人的键都混不进来。核不下来就交回原因，不猜。
//! 一条都没有的，只放宽作者的写法再试一次（`loose.rs`）。

use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::LazyLock;

use pulldown_cmark::{Event, Tag};
use regex::Regex;
use rusqlite::Connection;

use crate::bibtex::{Keys, Name, Row, ascii, bracket, unbracketed};
use crate::common::err;
use crate::import::commands::percent_decode;
use crate::import::intake::identify::trim_tail;
use crate::text::{halfwidth, is_han, title_norm};

use super::layout;

mod loose;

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

/// 著录里写的 DOI，小写。认 doi.org 的链接和直接写出来的；别家网址里带的不算，后面常接着别的路径。
/// 不用入库认 PDF 首页的 `find_doi`：那个要在杂乱的正文里宁短勿长，会切断带尖括号的老 DOI
fn doi_in(entry: &str) -> Option<String> {
    static BARE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)(\S*?)((?:https?://)?(?:dx\.|www\.)?doi\.org/[^\s"“”，。；：？！（）、》」]+)|(\S*?)\b(10\.\d{4,9}/[^\s"“”，。；：？！（）、》」]+)"#).unwrap());
    // 查询串和 # 后面的不是 DOI；DOI 自己带的这两个字在链接里是编过码的，所以先切再解
    let linked = |url: &str| {
        // 只看主机名，路径里夹着的不算
        let (host, path) = url.split_once("://").map_or(url, |(_, rest)| rest).split_once('/')?;
        let ours = ["doi.org", "dx.doi.org", "www.doi.org"].iter().any(|h| host.eq_ignore_ascii_case(h));
        Some(percent_decode(path.split(['?', '#']).next()?)).filter(|doi| ours && doi.starts_with("10."))
    };
    let mut text = String::new();
    for (event, _) in layout::events(entry) {
        match event {
            Event::Start(Tag::Link { dest_url, .. }) => {
                if let Some(doi) = linked(&dest_url) {
                    return Some(doi.to_lowercase());
                }
            }
            // `<AID…>` 这种会被当成标签
            Event::Text(t) | Event::Code(t) | Event::InlineHtml(t) => text.push_str(&t),
            Event::SoftBreak | Event::HardBreak => text.push(' '),
            _ => {}
        }
    }
    // 中文的句读留着，DOI 到那里为止
    let text: String = text.chars().map(|c| if "，；：？！（）".contains(c) { c } else { halfwidth(c) }).collect();
    BARE.captures_iter(&text).find_map(|m| {
        // 前面还有网址的，是别家网址里带的
        let ahead = m.get(1).or(m.get(3)).map_or("", |a| a.as_str());
        if ahead.contains("://") {
            return None;
        }
        let doi = m.get(2).map_or_else(|| Some(m[4].to_string()), |url| linked(url.as_str()))?;
        Some(trim_tail(&doi).to_lowercase())
    })
}

struct Item {
    title: String,
    norm: String,
    /// 每个词后面贴着的 `+`、`#`（`norm` 里没有）：「C++」「C#」「C」不是一个词
    signs: Vec<String>,
    /// 刊名、书名、出版社：几条分不清时看著录写了谁的
    venues: Vec<String>,
    /// 不是太短、随处可见的题名
    long: bool,
    /// 题名切成三段，和第一作者的姓：找像的时先拿它们筛
    thirds: Vec<String>,
    family: Vec<String>,
    /// 署名的式子，用到才编
    names: OnceCell<Rc<Names>>,
}

impl Item {
    fn new(row: &Row, venues: Vec<String>) -> Self {
        let title = crate::text::html_to_text(row.title.as_deref().unwrap_or_default());
        let norm = title_norm(&title);
        let letters: Vec<char> = norm.chars().collect();
        Self {
            signs: Reference::split(&title).signs(), venues, long: long_enough(&norm),
            thirds: letters.chunks(letters.len().div_ceil(3).max(1)).map(|part| part.iter().collect::<String>().trim().to_string()).collect(),
            family: row.first_author().and_then(|name| name.family.as_deref().or(name.literal.as_deref())).map(words).unwrap_or_default(),
            names: OnceCell::new(), title, norm,
        }
    }
}

pub(super) struct Library {
    keys: Keys,
    /// 和 `keys.rows` 一一对应
    items: Vec<Item>,
    /// 署名一样的共用一个式子：编一个要几十微秒，占几十 KB
    forms: RefCell<HashMap<Option<String>, Rc<Names>>>,
}

/// 对上的一条
pub(super) struct Hit {
    pub(super) id: i64,
    /// 凭什么对上的：`DOI` 或 `题名`
    pub(super) by: &'static str,
    /// 要提醒的
    pub(super) notes: Vec<String>,
}

/// 没对上
pub(super) struct Miss {
    pub(super) reason: String,
    /// 像的那几条；库里一条像的都没有是空的
    pub(super) candidates: Vec<i64>,
}

type Found = Result<Hit, Miss>;

/// 作者题名都说得通的一条
struct Fit {
    at: usize,
    /// 并掉的跟到留下的那条
    now: usize,
    credit: Credit,
    /// 题名是著录里的哪几个词
    place: (usize, usize),
}

impl Library {
    pub(super) fn load(c: &Connection) -> Result<Self, String> {
        let keys = Keys::load(c)?;
        let mut venues: HashMap<i64, Vec<String>> = HashMap::new();
        let fields = [crate::fields::CONTAINER_FIELDS, &["publisher", "university"]].concat().join("','");
        let mut st = c.prepare(&format!("SELECT item_id, value FROM item_fields WHERE field IN ('{fields}')")).map_err(err)?;
        for found in st.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?))).map_err(err)? {
            let (id, venue) = found.map_err(err)?;
            venues.entry(id).or_default().push(title_norm(&venue));
        }
        let items = keys.rows.iter().map(|r| Item::new(r, venues.remove(&r.id).unwrap_or_default())).collect();
        Ok(Library { keys, items, forms: RefCell::default() })
    }

    /// 第 `at` 条的署名能写成什么样
    fn names(&self, at: usize) -> &Names {
        self.items[at].names.get_or_init(|| {
            let mut forms = self.forms.borrow_mut();
            let id = forms.len();
            forms.entry(Names::form(&self.keys.rows[at])).or_insert_with_key(|form| {
                Rc::new(Names { id, form: form.as_deref().and_then(|form| Regex::new(form).ok()) })
            }).clone()
        })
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
                Some((at, Err(()))) => return Err(self.miss(&[*at], format!("著录的 DOI 是《{}》的，题名、作者却对不上。", self.items[*at].title))),
                None => {}
            }
        }

        // DOI 写的是另一篇的不算
        let other_doi = |at: usize| doi.is_some() && rows[at].doi.is_some();
        let mut fits: Vec<Fit> = (0..rows.len()).filter(|at| usable(*at) && reference.text.contains(&self.items[*at].norm)).filter_map(|at| {
            let (now, item) = (self.keys.standing(at), &self.items[at]);
            if other_doi(at) || other_doi(now) || reference.another_kind(&rows[at].item_type) {
                return None;
            }
            let (credit, place) = reference.credits(item, self.names(at))?;
            (by_key.contains(&at) || (credit == Credit::Same && item.long)).then_some(Fit { at, now, credit, place })
        }).collect();
        // 题名更长的也整个对上了，短的只是它的开头
        let places: Vec<_> = fits.iter().map(|f| f.place).collect();
        fits.retain(|f| !places.iter().any(|(from, to)| *from == f.place.0 && *to > f.place.1));
        // 还剩几条：依次看年份、作者写没写、著录写了谁的刊名或出版社、在不在回收站
        let narrow = |fits: &mut Vec<Fit>, keep: &dyn Fn(&Fit) -> bool| if fits.iter().any(keep) { fits.retain(keep) };
        narrow(&mut fits, &|f| reference.has_year(&rows[f.now]));
        narrow(&mut fits, &|f| f.credit == Credit::Same);
        narrow(&mut fits, &|f| [f.at, f.now].iter().any(|at| self.items[*at].venues.iter().any(|v| reference.places(v).any(|(from, _)| from > f.place.1))));
        narrow(&mut fits, &|f| !rows[f.now].trashed);
        // 键指到的在前；几条并成一条的只算一条
        fits.sort_by_key(|f| by_key.iter().position(|k| *k == f.at).unwrap_or(usize::MAX));
        let mut seen = HashSet::new();
        fits.retain(|f| seen.insert(f.now));
        let ids = |fits: &[Fit]| fits.iter().map(|f| rows[f.now].id.to_string()).collect::<Vec<_>>().join("、");
        match fits.as_slice() {
            [] => {}
            [Fit { at, credit, place, .. }, rest @ ..] if rest.is_empty() || by_key.contains(at) => {
                let mut notes = Vec::new();
                if !rest.is_empty() {
                    notes.push(format!("库里还有编号 {}，作者题名年份都一样", ids(rest)));
                }
                if rows[*at].people.is_empty() && *credit == Credit::Unsaid {
                    notes.push("库里这条没有作者，核对一下".into());
                } else if *credit == Credit::Unsaid && !reference.mentions(&rows[*at]) {
                    notes.push("著录里没找到库里写的作者".into());
                }
                notes.extend(reference.trailing(place.1).map(|more| format!("著录的题名后面还有「{more}」，核对一下")));
                notes.extend(doi.map(|_| "库里这条没有 DOI".into()));
                return Ok(self.used(&reference, &by_key, *at, "题名", notes));
            }
            many => return Err(self.miss(&many.iter().map(|f| f.now).collect::<Vec<_>>(), format!("库里有 {} 条题名相同（编号 {}），分不出是哪条。", many.len(), ids(many)))),
        }
        if let Some(found) = self.loosely(&reference, &by_key, doi.is_some()) {
            return found;
        }
        if let Some(at) = by_key.iter().find(|at| reference.slipped(&self.items[**at], self.names(**at))) {
            return Err(self.miss(&[*at], format!("题名和库里的《{}》差一两个字，核对一下。", self.items[*at].title)));
        }
        Err(by_key.first().map_or_else(|| self.miss(&[], "文献库里没有。".into()), |at| {
            self.miss(&[*at], format!("键对上的是《{}》，和著录不是同一篇，库里也没有别的对得上。", self.items[*at].title))
        }))
    }

    /// `at`：像的那几条，并掉的算留下的那条
    fn miss(&self, at: &[usize], reason: String) -> Miss {
        Miss { reason, candidates: at.iter().map(|at| self.keys.rows[self.keys.standing(*at)].id).collect() }
    }

    pub(super) fn title(&self, id: i64) -> &str {
        self.keys.rows.iter().position(|r| r.id == id).map_or("", |at| &self.items[at].title)
    }

    /// 键没指着谁、[`Library::find`] 说没有的，再看库里有没有像的：题名整个对上、作者或 DOI 或类型对不上的，
    /// 同一作者同一年、题名差一两个字或只差副题的。只给引用体检用，一条都不算对上
    pub(super) fn similar(&self, entry: &str) -> Option<Miss> {
        const MOST: usize = 5;
        let rows = &self.keys.rows;
        let reference = Reference::new(&plain(entry));
        let (doi, said) = (doi_in(entry), words(&reference.raw));
        let mut found: Vec<(usize, String)> = Vec::new();
        for at in 0..rows.len() {
            let now = self.keys.standing(at);
            if rows[now].trashed || !self.items[at].long || found.iter().any(|(seen, _)| *seen == now) {
                continue;
            }
            found.extend(self.resembles(&reference, doi.as_deref(), &said, at, now).map(|why| (now, why)));
            if found.len() == MOST {
                break;
            }
        }
        let at: Vec<usize> = found.iter().map(|(now, _)| *now).collect();
        match found.as_slice() {
            [] => None,
            [(_, why)] => Some(self.miss(&at, why.clone())),
            [(_, why), ..] => Some(self.miss(&at, format!("库里有几条像的，都核不下来。头一条：{why}"))),
        }
    }

    fn resembles(&self, reference: &Reference, doi: Option<&str>, said: &[String], at: usize, now: usize) -> Option<String> {
        let (item, row) = (&self.items[at], &self.keys.rows[at]);
        let dated = reference.has_year(row) || reference.has_year(&self.keys.rows[now]);
        let whole = reference.text.contains(&item.norm)
            && reference.places(&item.norm).any(|(from, to)| reference.ends(from, to) && reference.signed(item, (from, to)) && reference.led(from));
        if whole {
            let same = reference.credits(item, self.names(at)).is_some_and(|(credit, _)| credit == Credit::Same);
            return match same {
                true if doi.is_some() && [at, now].iter().any(|at| self.keys.rows[*at].doi.as_deref().is_some_and(|own| Some(own) != doi)) => Some("DOI"),
                true => Some("文献类型"),
                false => dated.then_some("作者"),
            }.map(|what| format!("题名和库里的《{}》一样，{what}对不上。", item.title));
        }
        // 先看年份和第一作者的姓，省得每条都去编作者的式子
        let author = || !item.family.is_empty() && item.family.iter().all(|w| said.iter().any(|s| s.contains(w.as_str())));
        // 差一两个字的、只写了主题名的，题名切三段总有一段原样在
        let near = || item.thirds.iter().any(|part| reference.text.contains(part.as_str()));
        (dated && author() && near() && (reference.slipped(item, self.names(at)) || reference.shortened(&item.norm, self.names(at))))
            .then(|| format!("作者、年份和库里的《{}》一样，题名不完全一样。", item.title))
    }

    /// DOI 相同的这条，题名、作者也说得通吗：交回要提醒的；明显是另一篇是 `Err`
    fn agrees(&self, reference: &Reference, at: usize) -> Result<Vec<String>, ()> {
        let (item, names) = (&self.items[at], self.names(at));
        if reference.credits(item, names).is_some() {
            Ok(Vec::new())
        } else if item.long && reference.places(&item.norm).any(|place| reference.signed(item, place)) {
            Ok(vec!["作者和库里的对不全，核对一下".into()])
        } else if reference.shortened(&item.norm, names) || reference.slipped(item, names) {
            Ok(vec![format!("题名和库里的《{}》不完全一样，核对一下", item.title)])
        } else {
            Err(())
        }
    }

    /// 定了用 `at`（并掉的换成留下的那条），把站主该知道的写出来
    fn used(&self, reference: &Reference, by_key: &[usize], at: usize, by: &'static str, mut notes: Vec<String>) -> Hit {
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
        Hit { id: row.id, by, notes }
    }
}

/// 太短的题名（「信任」「Trust」）在别的著录里也常见，没有键指着就不认
fn long_enough(norm: &str) -> bool {
    if norm.chars().any(is_han) { norm.chars().filter(|c| is_han(*c)).count() >= 4 } else { norm.split(' ').count() >= 2 && norm.len() >= 8 }
}

/// 词后面有意义的符号（「C++」「C#」），连同上标、乐谱的写法
const SIGNS: [char; 4] = ['+', '#', '⁺', '♯'];

struct Token {
    /// 在 `Reference::raw`、在 `Reference::text` 里的字节
    raw: Range<usize>,
    text: Range<usize>,
    /// 在括号里：年份、国别、（编）
    aside: bool,
}

/// 一段著录：归一成和 `title_norm` 一样的字，另记住每个词在原文哪里
struct Reference {
    /// 原文，全角的转成半角
    raw: String,
    text: String,
    tokens: Vec<Token>,
    /// 出版年可能是哪几个
    years: Vec<i64>,
    /// GB/T 7714 的文献类型标记（`[J]`、`[M/OL]`）在原文哪里、是什么：题名到它为止
    marker: Option<(Range<usize>, String)>,
    /// [`Reference::titles`] 照哪种署名算过的
    titled: RefCell<HashMap<usize, Rc<[Range<usize>]>>>,
}

/// 题名对上以后，著录写的作者
#[derive(Clone, Copy, PartialEq)]
enum Credit {
    /// 就是这一条的（两边都没有作者也算）
    Same,
    /// 题名前面没写，或者库里没写
    Unsaid,
}

/// 正文里的四位数，网址、DOI、页码、[访问日期] 里的不算
fn years(entry: &str) -> Vec<i64> {
    static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:https?://|www\.|\b10\.\d{4,9}/)[!-~]+").unwrap());
    static ASIDE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)[\[【]\s*\d{4}\s*[-./年][^\]】]*[\]】]|\b(?:retrieved|accessed)\b[^.;]*|[:,]\s*\d+\s*[-–—]\s*\d{3,}|\bpp?\.\s*[\d–—-]+|\d+\s*页").unwrap());
    let entry: String = LINK.replace_all(entry, " ").chars().map(halfwidth).collect();
    ASIDE.replace_all(&entry, " ").split(|c: char| !c.is_ascii_digit()).filter(|n| n.len() == 4).filter_map(|n| n.parse().ok()).collect()
}

impl Reference {
    fn new(entry: &str) -> Self {
        static MARKER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)[\[【]\s*(DB|CP|EB|DS|CM|[MCNJDRSPGAZ])\s*(?:/\s*(?:OL|CD|MT|DK)\s*)?[\]】]").unwrap());
        let split = Self::split(entry);
        let marker = MARKER.captures(&split.raw).map(|m| (m.get(0).unwrap().range(), m[1].to_uppercase()));
        Self { years: years(entry), marker, ..split }
    }

    /// 只拆成词：不找年份和文献类型标记
    fn split(entry: &str) -> Self {
        let raw: String = entry.chars().map(halfwidth).collect();
        let (mut text, mut tokens, mut depth) = (String::new(), Vec::<Token>::new(), 0);
        let mut open = false;
        for (at, c) in raw.char_indices() {
            depth = bracket(c, depth);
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
            (token.raw.end, token.text.end) = (at + c.len_utf8(), text.len());
        }
        Self { raw, text, tokens, years: Vec::new(), marker: None, titled: RefCell::default() }
    }

    fn has_year(&self, row: &Row) -> bool {
        row.year.is_some_and(|y| self.years.contains(&y))
    }

    /// 期刊论文、书写成了另一种，或者只有一边是学位论文；带 `//` 的、别的类型不判
    fn another_kind(&self, item_type: &str) -> bool {
        let kind = match item_type { "journalArticle" => "J", "book" => "M", "thesis" => "D", "conferencePaper" => "C", _ => return false };
        self.marker.as_ref().is_some_and(|(at, k)| matches!(k.as_str(), "J" | "M" | "D" | "C") && k != kind
            // 会议论文常写成 [J]、[M]
            && ((kind == "D" || k == "D") || (kind != "C" && k != "C")) && !self.raw[at.end..].trim_start().starts_with("//"))
    }

    fn word(&self, at: usize) -> &str {
        &self.text[self.tokens[at].text.clone()]
    }

    /// 题名整个出现的地方：第几个词起、到第几个词
    fn places<'a>(&'a self, norm: &'a str) -> impl Iterator<Item = (usize, usize)> + 'a {
        self.text.match_indices(norm).filter(|_| !norm.is_empty()).filter_map(|(at, _)| {
            let first = self.tokens.binary_search_by_key(&at, |t| t.text.start).ok()?;
            Some((first, self.tokens.binary_search_by_key(&(at + norm.len()), |t| t.text.end).ok()?))
        })
    }

    /// 第 `at` 个词后面贴着的 `+`、`#`；空开写的、「A+B」中间的加号只是「和」，不算
    fn sign(&self, at: usize) -> String {
        let mut rest = self.raw[self.tokens[at].raw.end..].chars().peekable();
        let mut run = String::new();
        while let Some(c) = rest.next_if(|c| !c.is_whitespace() && !c.is_alphanumeric()) {
            run.push(match c { '⁺' => '+', '♯' => '#', _ => c });
        }
        if run == "+" && rest.peek().is_some_and(|c| c.is_alphanumeric()) { String::new() } else { run.replace(|c| !matches!(c, '+' | '#'), "") }
    }

    fn signs(&self) -> Vec<String> {
        (0..self.tokens.len()).map(|at| self.sign(at)).collect()
    }

    /// 归一后一样的这几个词，`+`、`#` 也一样
    fn signed(&self, item: &Item, (from, to): (usize, usize)) -> bool {
        (from..=to).map(|at| self.sign(at)).eq(item.signs.iter().cloned())
    }

    /// 题名在著录里、断得开，作者也没写成别人的地方；`+`、`#` 还没比
    fn credited(&self, norm: &str, names: &Names) -> Vec<(Credit, (usize, usize))> {
        self.places(norm).filter(|(from, to)| self.ends(*from, *to)).filter_map(|place| Some((names.lead(self, place.0)?, place))).collect()
    }

    /// 题名在著录里、确实是这一篇的题名，作者也没写成别人；连同题名在哪
    fn credits(&self, item: &Item, names: &Names) -> Option<(Credit, (usize, usize))> {
        self.credited(&item.norm, names).into_iter().find(|(_, place)| self.signed(item, *place))
    }

    /// 第 `from` 个词前面的署名，写成好对的样子：括号里的去掉，年份换成 `#`，逗号这类隔开的用 `,`、别的用空格
    fn byline(&self, from: usize) -> String {
        let (mut out, mut end) = (String::new(), 0);
        for (at, token) in self.tokens[..from].iter().enumerate() {
            let word = self.word(at);
            // 「2021a」「2012年3月」；(n.d.)、(in press)
            let digits = word.chars().take_while(char::is_ascii_digit).count();
            let dated = digits == 4 || (token.aside && matches!(word, "d" | "nd" | "press" | "forthcoming"));
            if (token.aside && !dated) || word == "the" {
                continue;
            }
            if !out.is_empty() {
                out.push(if self.raw[end..token.raw.start].contains([',', ';', '&', '、']) { ',' } else { ' ' });
            }
            out.push_str(&if dated { "#".into() } else { fold(word) });
            end = token.raw.end;
        }
        out
    }

    /// 第 `from` 个词前面只有一段（署名）：有两段的，前一篇的题名多半夹在中间
    fn one_part(&self, from: usize) -> bool {
        self.unbroken(&self.tokens[..from].iter().filter(|t| !t.aside).collect::<Vec<_>>())
    }

    /// 同上，署名后面可以再跟年份；前面什么都没写的也算
    fn led(&self, from: usize) -> bool {
        let before: Vec<&Token> = self.tokens[..from].iter().filter(|t| !t.aside).collect();
        self.unbroken(match before.split_last() {
            Some((last, rest)) if last.raw.len() == 4 && self.raw[last.raw.clone()].bytes().all(|b| b.is_ascii_digit()) => rest,
            _ => &before,
        })
    }

    fn unbroken(&self, before: &[&Token]) -> bool {
        before.windows(2).all(|w| {
            let gap = &self.raw[w[0].raw.end..w[1].raw.start];
            !gap.contains(['。', ':', '《', '"', '“', '?', '!', '(']) && (!gap.contains('.') || gap.contains([',', ';', '&']) || w[1].raw.len() == 1)
        })
    }

    /// 著录里有没有提到第一作者
    fn mentions(&self, row: &Row) -> bool {
        let first = row.first_author().and_then(person).and_then(|p| Regex::new(&format!("(?:^|[ ,]){p}")).ok());
        first.is_none_or(|p| p.is_match(&self.byline(self.tokens.len())))
    }

    /// 从第 `from` 个词起的题名，到第 `to` 个词是不是写完了：后面还有副题、没断开的字都不算
    fn ends(&self, from: usize, to: usize) -> bool {
        let end = self.tokens[to].raw.end;
        if let Some((marker, kind)) = &self.marker {
            // 标准号、专利号写在题名和标记之间
            let code = |s: &str| matches!(kind.as_str(), "S" | "P") && s.contains(|c: char| c.is_ascii_digit()) && !s.contains(|c: char| is_han(c) || c.is_lowercase());
            return self.raw.get(end..marker.start).is_some_and(|rest| !rest.contains(char::is_alphanumeric) || code(rest));
        }
        let mut rest = self.raw[end..].trim_start_matches(SIGNS).chars().peekable();
        let (mut quoted, mut spaced) = (false, false);
        while let Some(c) = rest.next() {
            match c {
                '》' => (quoted, spaced) = (true, false),
                '"' | '”' | '\'' | '’' | '」' | '』' | ')' | ']' | '〕' | '】' => spaced = false,
                // 「2.0」
                '.' => return !rest.peek().is_some_and(char::is_ascii_digit),
                '。' | '?' | '!' | ';' | '/' | '(' | '[' | '〔' | '【' => return true,
                // 逗号隔开的写法，题名前面也是逗号或引号；「题名, 2019」也行
                ',' => return quoted || self.raw[..self.tokens[from].raw.start].trim_end().ends_with([',', '"', '“', '\'', '‘', '「', '『'])
                    || rest.find(|c| !c.is_whitespace()).is_some_and(|c| c.is_ascii_digit()),
                c if c.is_whitespace() => spaced = true,
                c => return quoted && spaced && c.is_alphanumeric(),
            }
        }
        true
    }

    /// 题名后面括号里的话，版次、卷期、学位论文这些除外：可能是另一篇的题名（「（下）」「(children)」）
    fn trailing(&self, to: usize) -> Option<&str> {
        static USUAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\W*(?:第|vols?\b|nos?\b|pp?\b|ser\b)?\W*\d|版|本|论文|译|\b(?:eds?|edition|rev|thesis|dissertation|trans)\b").unwrap());
        let (more, _) = self.raw[self.tokens[to].raw.end..].trim_start_matches(SIGNS).trim_start().strip_prefix('(')?.split_once(')')?;
        (!USUAL.is_match(more)).then_some(more)
    }

    /// 著录里能当题名的各段：前面是这一条的作者，后面断得开
    fn titles(&self, names: &Names) -> Vec<&str> {
        let found = self.titled.borrow_mut().entry(names.id).or_insert_with(|| {
            let starts = (0..self.tokens.len()).filter(|from| names.lead(self, *from) == Some(Credit::Same));
            starts.flat_map(|from| (from..self.tokens.len()).filter(move |to| self.ends(from, *to)).map(move |to| (from, to)))
                .map(|(from, to)| self.tokens[from].text.start..self.tokens[to].text.end).collect()
        }).clone();
        found.iter().map(|title| &self.text[title.clone()]).collect()
    }

    /// 只写了主题名，或比库里的多个副题
    fn shortened(&self, norm: &str, names: &Names) -> bool {
        let starts = |long: &str, short: &str| long.strip_prefix(short).is_some_and(|rest| rest.starts_with(' '));
        self.titles(names).into_iter().any(|t| starts(norm, t) || starts(t, norm))
    }

    /// 题名只差 `+`、`#`，或一两个字。短的不算（「社会信任」「社会资本」），数字不同的不算（年鉴的年份、第几卷）
    fn slipped(&self, item: &Item, names: &Names) -> bool {
        let norm = item.norm.as_str();
        let places = self.credited(norm, names);
        if !places.is_empty() {
            return !places.iter().any(|(_, place)| self.signed(item, *place));
        }
        let letters = |s: &str| s.chars().filter(|c| *c != ' ').collect::<Vec<char>>();
        let digits = |s: &[char]| s.iter().filter(|c| c.is_numeric()).copied().collect::<Vec<char>>();
        let wanted = letters(norm);
        // 原样的题名就在里面的，是连着前后别的字，不算差
        wanted.len() >= 8 && self.titles(names).into_iter().filter(|t| !t.contains(norm)).map(letters).any(|t| t.len().abs_diff(wanted.len()) <= 2 && digits(&t) == digits(&wanted) && distance(&t, &wanted) <= 2)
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

/// 西文去掉重音；别的文字原样
fn fold(word: &str) -> String {
    Some(ascii(word)).filter(|a| !a.is_empty() && !word.contains(is_han)).unwrap_or_else(|| word.into())
}

fn words(s: &str) -> Vec<String> {
    title_norm(s).split(' ').filter(|w| !w.is_empty() && *w != "the").map(fold).collect()
}

/// 前 `keep` 个字必有，后面的写到哪都行
fn cut(letters: &[char], keep: usize) -> String {
    let keep = keep.min(letters.len());
    letters[..keep].iter().collect::<String>() + &letters[keep..].iter().rev().fold(String::new(), |rest, c| format!("(?:{c}{rest})?"))
}

/// 名的各种写法：写全、写短（Dan、Daniel）、首字母分开写或连写；库里没有的中间名放过
fn given_names(given: &[String]) -> String {
    let mut tail = "(?: [a-z])*".to_string();
    let mut form = String::new();
    for name in given.iter().rev() {
        let letters: Vec<char> = name.chars().collect();
        form = if name.contains(is_han) { name.clone() } else { format!("(?:{name}[a-zа-я]*|{}|{})", cut(&letters, 3), letters[0]) } + &tail;
        tail = format!("(?: {form})?");
    }
    let initials: Vec<char> = given.iter().filter_map(|g| g.chars().next()).collect();
    if given.iter().any(|g| g.contains(is_han)) { form } else if initials.len() == 1 { format!("(?:{form}|{}[a-z]?)", initials[0]) } else { format!("(?:{form}|{})", cut(&initials, 1)) }
}

/// 拆成姓和名（各是几个词）。单栏的最后一段当姓：「[美] 约翰·史密斯」「Jane Smith」；机构不拆
fn parts(name: &Name) -> Option<(Vec<String>, Vec<String>)> {
    let column = |s: &Option<String>| s.as_deref().map(words).unwrap_or_default();
    let (family, given) = (column(&name.family), column(&name.given));
    if !family.is_empty() {
        return Some((family, given));
    }
    let literal = name.literal.as_deref().filter(|l| !crate::import::complete::org_like(l))?;
    let mut given = Some(words(&unbracketed(literal))).filter(|w| !w.is_empty()).unwrap_or_else(|| words(literal));
    Some((vec![given.pop()?], given))
}

/// 一个人在署名里的写法（正则）：姓在前、名在前都行，名只和自己的姓配；中文两栏的名字要连名带姓
fn person(name: &Name) -> Option<String> {
    let Some((family, given)) = parts(name) else {
        // 机构要写全；「&」和 and、逗号混着写都行
        let whole: Vec<String> = words(name.literal.as_deref()?).into_iter().filter(|w| w != "and").collect();
        return Some(whole.join("[ ,](?:and[ ,])?")).filter(|w| !w.is_empty());
    };
    let single = name.family.as_deref().map(words).unwrap_or_default().is_empty();
    let han = family.concat().contains(is_han);
    // 「张 三」
    let family = if han { family.concat().chars().map(String::from).collect::<Vec<_>>().join(" ?") } else { family.join(" ") };
    if given.is_empty() {
        return Some(family);
    }
    let given = given_names(&given);
    let (after, before) = if han { (" ?", " ?") } else { ("[ ,]", " ") };
    let whole = if han && !single { "" } else { "?" };
    Some(format!("(?:{family}(?:{after}{given}){whole}|{given}{before}{family})(?:[ ,](?:jr|sr|ii|iii))?"))
}

/// 库里一条的署名能写成什么样。署名一样的是同一个 `id`
struct Names {
    id: usize,
    form: Option<Regex>,
}

impl Names {
    /// 第一作者在最前，后面的照先后、可以不写全；译者、编者跟在作者后面，次序不论。库里没写译者的，著录写了也行
    fn form(row: &Row) -> Option<String> {
        const AND: &str = "(?:[ ,](?:and[ ,])?|[ ,]?[和与與及暨][ ,]?)";
        const WROTE: &str = "(?:[ ,]?(?:主编|主編|编著|編著|合著|编|編|著)|[ ,](?:eds?|editors?))?";
        const HELPED: &str = "(?:[ ,]?(?:译|譯|校)|[ ,](?:trans|translators?))?";
        let rank = row.people.iter().map(|n| n.rank).min().unwrap_or(0);
        let (leads, others): (Vec<&Name>, Vec<&Name>) = row.people.iter().partition(|n| n.rank == rank);
        // 几百人署名的只看前面的，正则太大编不出来
        let mut leads = leads.into_iter().filter_map(person).take(60);
        let mut others: Vec<String> = others.into_iter().filter_map(person).take(20).collect();
        if others.is_empty() {
            others.push("[一-鿿]{2,6}(?:[ ,][一-鿿]{2,6})*[ ,]?[译譯]".into());
        }
        leads.next().map(|first| {
            let rest: String = leads.map(|p| format!("(?:{AND}{p}{WROTE})?")).collect();
            format!("^{first}{WROTE}{rest}(?:(?:[ ,]et al|[ ,]and others|[ ,]?等){WROTE})?(?:{AND}(?:{}){WROTE}{HELPED})*(?:[ ,]?#)?$", others.join("|"))
        })
    }

    /// 题名从第 `from` 个词起，前面写的是谁；有一个字说不清就是 `None`
    fn lead(&self, reference: &Reference, from: usize) -> Option<Credit> {
        static NOBODY: LazyLock<Regex> = LazyLock::new(|| Regex::new("^(?:佚名|anon|anonymous)?(?:[ ,]?#)?$").unwrap());
        let byline = reference.byline(from);
        if NOBODY.is_match(&byline) {
            // 「（王五）. 题名」：有人，只是写在括号里
            let named = byline.is_empty() && (0..from).any(|at| reference.word(at).chars().filter(|c| c.is_alphabetic()).count() > 1);
            return if named { None } else { Some(if self.form.is_none() { Credit::Same } else { Credit::Unsaid }) };
        }
        match &self.form {
            Some(names) => names.is_match(&byline).then_some(Credit::Same),
            None => reference.one_part(from).then_some(Credit::Unsaid),
        }
    }
}

#[cfg(test)]
pub(super) fn normalized(raw: &str) -> String {
    Reference::new(raw).text
}
