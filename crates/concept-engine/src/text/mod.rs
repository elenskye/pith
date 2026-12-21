//! 文本层：一本书 → 单元（篇、章、节、导读、注释、前后附）→ 段落（角色、段落号、页码）。
//!
//! - **角色**靠规则认，不看 class 名（两本真实 EPUB 的 class 名都没有意义）：
//!   1. 先按目录项的文字分单元：「Book One / 第一编」是篇，「CHAPTER I / 第一章」是章，「PART I / 第一部分」是节，
//!      「导读 / 导言 / Analytical Introduction」是导读，「Notes / 注释 / Footnotes」是注释，「Contents / 目录 / Index / 版权页 / 序」等是前后附；
//!      上一层是导读、注释、前后附的，下面都跟着它。平铺的目录里，「Footnotes」后面同层的「Page 60」和夹在中间的章名也都是注释；
//!      单元名就是书名（或书名加卷册）的是书名页，它自己名下的段落算前后附；光写着「Introduction」、不在任何一篇里、
//!      后面隔着目录或书名页才到正文的，是编者的导读。
//!   2. 篇、章、节和其他正文单元里再逐块认：h1–h6、单元开头全是粗体或链接、或和目录文字一样的是标题；
//!      短的 `blockquote`（或 epub:type 是 marginalia / sidebar 的）是旁注；
//!      以「［1］」这类标记开头、并且是注释引用指向的（或者前面正文里有同一个标记）的段落开始「注释区」，到单元结尾都是注释；
//!      epub:type 是 footnote / endnote 的是注释；其余是正文。数据表格整张算一段正文（一行一行，格之间是制表符）。
//! - **段落号**只给正文：「篇.章.段」（Glasgow 式，`I.iii.5`）或「章.段」（`3.5`）；目录有篇、章两层时默认前一种。
//!   旁注、注释挂到前面的正文段上（注释先找带同一个引用标记的正文段）。
//! - **页码**：段落开头所在的页，加上段内的分页点（按字符位置）；一句引文的页码按它在段内的位置算，跨页写「110–111」。
//! - 原文一个字不改：小型大写照样取字（`T<small>HE</small>` → `THE`）；只有注释的引用标记（上标的「［1］」）不进正文，记下位置。

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

#[cfg(test)]
use crate::epub::{self, Block};

mod labels;
mod parse;
mod preview;

pub use labels::{roman, parse_chinese_number};
use labels::{intro_like, short_label};
#[cfg(test)]
use labels::{Label, parse_roman, parse_english_number, classify, page_like, title_like, bare_introduction};
pub use parse::{from_epub, from_book};
#[cfg(test)]
use parse::leading_note_marker;
pub use preview::{RoleCounts, UnitPreview, Preview, preview};

/// 解析器版本：规则变了就改，存下的文本记着它
pub const PARSER_VERSION: &str = "concept-text-3";

/// 离上一个页码标记超过这么多字（中日韩一个字算 3 个），接着往下带的页码就不可信了，当作没有页码。
/// 1.1.0 真实验收时发现：Penguin 版第一卷（第一至三篇）有页码，第二卷（第四、五篇）的 EPUB 里一个页码标记都没有，
/// 以前一直把第一卷最后的「570」往下带，两篇书都成了第 570 页
pub const STALE_PAGE: usize = 5_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// 原著正文
    Body,
    Heading,
    /// 旁注（页边提要）
    Sidenote,
    /// 脚注、尾注、译者按
    Note,
    /// 导读、导言
    Guide,
    /// 前后附：目录、前言、索引、版权页……
    Matter,
}

impl Role {
    pub const ALL: [Role; 6] = [Role::Body, Role::Heading, Role::Sidenote, Role::Note, Role::Guide, Role::Matter];

    pub fn label(self) -> &'static str {
        match self {
            Role::Body => "正文",
            Role::Heading => "标题",
            Role::Sidenote => "旁注",
            Role::Note => "注释",
            Role::Guide => "导读",
            Role::Matter => "前后附",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Role::Body => "body",
            Role::Heading => "heading",
            Role::Sidenote => "sidenote",
            Role::Note => "note",
            Role::Guide => "guide",
            Role::Matter => "matter",
        }
    }

    pub fn from_key(s: &str) -> Option<Role> {
        Role::ALL.into_iter().find(|r| r.key() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitKind {
    Book,
    Chapter,
    /// 章里的一节（段落号接着章往下编）
    Section,
    /// 不在章里的正文单元（「引言和本书计划」）
    Part,
    /// 只装着别的单元（「The Wealth of Nations」「《国富论》（上）」）
    Container,
    Guide,
    Notes,
    Matter,
}

impl UnitKind {
    pub fn key(self) -> &'static str {
        match self {
            UnitKind::Book => "book",
            UnitKind::Chapter => "chapter",
            UnitKind::Section => "section",
            UnitKind::Part => "part",
            UnitKind::Container => "container",
            UnitKind::Guide => "guide",
            UnitKind::Notes => "notes",
            UnitKind::Matter => "matter",
        }
    }

    pub fn from_key(s: &str) -> Option<UnitKind> {
        [UnitKind::Book, UnitKind::Chapter, UnitKind::Section, UnitKind::Part, UnitKind::Container, UnitKind::Guide, UnitKind::Notes, UnitKind::Matter].into_iter().find(|k| k.key() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Numbering {
    /// 篇.章.段：I.iii.5
    Glasgow,
    /// 章.段：3.5
    Chapter,
    /// 只有段：5（短 PDF）
    Plain,
}

impl Numbering {
    pub fn key(self) -> &'static str {
        match self {
            Numbering::Glasgow => "glasgow",
            Numbering::Chapter => "chapter",
            Numbering::Plain => "plain",
        }
    }

    pub fn from_key(s: &str) -> Option<Numbering> {
        [Numbering::Glasgow, Numbering::Chapter, Numbering::Plain].into_iter().find(|n| n.key() == s)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Unit {
    pub index: usize,
    pub kind: UnitKind,
    pub label: String,
    /// 章是「I.iii」（Glasgow）或「3」；别的单元见 `unit_key`
    pub key: String,
    pub depth: u32,
    pub parent: Option<usize>,
    /// 第几篇、第几章（从目录文字里读出来的序号）
    pub book: Option<u32>,
    pub chapter: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageBreak {
    /// 段内第几个字之前分页（按字符）
    pub at: usize,
    pub page: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Paragraph {
    /// 在全书里的顺序，从 0 起
    pub seq: usize,
    /// 编段落号的单元（章里的节记成它的章）；导读、注释、前后附是它们自己的单元
    pub unit: usize,
    pub role: Role,
    /// 正文段的序号（单元内从 1 起）
    pub number: Option<u32>,
    /// 段落号或别的引用名，全书唯一：I.i.3、I.i.3 旁注、I.i 注 1、前三章导读 ¶2
    pub key: String,
    /// 旁注、注释挂在哪个正文段上（seq）
    pub attached: Option<usize>,
    pub text: String,
    /// 段落开头在哪一页（版本里没有页码就是空）
    pub page: Option<String>,
    pub breaks: Vec<PageBreak>,
    /// 注释开头的标记（「1」）
    pub marker: Option<String>,
    /// 正文里注释引用的位置和标记（引用标记本身不在 `text` 里）
    pub noterefs: Vec<(usize, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Text {
    pub title: String,
    /// en / zh / 其他
    pub language: String,
    pub creators: Vec<String>,
    pub publisher: String,
    pub date: String,
    pub identifiers: Vec<String>,
    /// epub / pdf
    pub format: String,
    pub parser: String,
    pub numbering: Option<Numbering>,
    /// page-list / page-map / ncx-pagelist / anchors / pdf / none
    pub page_source: String,
    pub units: Vec<Unit>,
    pub paragraphs: Vec<Paragraph>,
    pub warnings: Vec<String>,
}

pub fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F)
}

impl Text {
    /// 按某种写法重新编段落号（解析后在预览里可以换）
    pub fn renumber(&mut self, numbering: Numbering) {
        self.numbering = Some(numbering);
        // 单元的引用名
        let mut part_no: HashMap<Option<u32>, u32> = HashMap::new();
        let keys: Vec<String> = (0..self.units.len())
            .map(|i| {
                let u = &self.units[i];
                match u.kind {
                    UnitKind::Chapter => match (numbering, u.book, u.chapter) {
                        (Numbering::Glasgow, Some(b), Some(c)) => format!("{}.{}", roman(b), roman(c).to_lowercase()),
                        (_, _, Some(c)) => c.to_string(),
                        _ => format!("U{}", i + 1),
                    },
                    UnitKind::Part | UnitKind::Book | UnitKind::Container => {
                        let base = if intro_like(&u.label) {
                            "Intro".to_string()
                        } else {
                            let n = part_no.entry(u.book).or_insert(0);
                            *n += 1;
                            format!("U{n}")
                        };
                        match (numbering, u.book, u.kind) {
                            (_, Some(b), UnitKind::Book) => roman(b),
                            (Numbering::Glasgow, Some(b), _) => format!("{}.{base}", roman(b)),
                            _ => base,
                        }
                    }
                    _ => short_label(&u.label),
                }
            })
            .collect();
        for (u, k) in self.units.iter_mut().zip(keys) {
            u.key = k;
        }
        let mut used: HashMap<String, u32> = HashMap::new();
        let mut unique = |k: String| -> String {
            let n = used.entry(k.clone()).or_insert(0);
            *n += 1;
            if *n == 1 { k } else { format!("{k} #{n}") }
        };
        let mut sidenotes: HashMap<usize, u32> = HashMap::new();
        let mut headings: HashMap<usize, u32> = HashMap::new();
        let mut others: HashMap<usize, u32> = HashMap::new();
        let mut note_parts: BTreeMap<(usize, String), u32> = BTreeMap::new();
        let mut keys = Vec::with_capacity(self.paragraphs.len());
        for i in 0..self.paragraphs.len() {
            let p = &self.paragraphs[i];
            let unit_key = &self.units[p.unit].key;
            let key = match p.role {
                Role::Body => match numbering {
                    Numbering::Plain => p.number.unwrap_or(0).to_string(),
                    _ => format!("{unit_key}.{}", p.number.unwrap_or(0)),
                },
                Role::Sidenote => {
                    let base = p.attached.map(|a| keys.get(a).cloned().unwrap_or_default()).unwrap_or_else(|| unit_key.clone());
                    let n = sidenotes.entry(p.attached.unwrap_or(usize::MAX - p.unit)).or_insert(0);
                    *n += 1;
                    if *n == 1 { format!("{base} 旁注") } else { format!("{base} 旁注 {n}") }
                }
                Role::Note if matches!(self.units[p.unit].kind, UnitKind::Chapter | UnitKind::Part | UnitKind::Book | UnitKind::Container | UnitKind::Section) => {
                    let marker = p.marker.clone().unwrap_or_else(|| "?".into());
                    let n = note_parts.entry((p.unit, marker.clone())).or_insert(0);
                    *n += 1;
                    let prefix = if numbering == Numbering::Plain { String::new() } else { format!("{unit_key} ") };
                    if *n == 1 { format!("{prefix}注 {marker}") } else { format!("{prefix}注 {marker}（{n}）") }
                }
                Role::Heading => {
                    let n = headings.entry(p.unit).or_insert(0);
                    *n += 1;
                    if *n == 1 { format!("{unit_key} 标题") } else { format!("{unit_key} 标题 {n}") }
                }
                _ => {
                    let n = others.entry(p.unit).or_insert(0);
                    *n += 1;
                    format!("{unit_key} ¶{n}")
                }
            };
            keys.push(unique(key));
        }
        for (p, k) in self.paragraphs.iter_mut().zip(keys) {
            p.key = k;
        }
    }

    pub fn paragraph(&self, key: &str) -> Option<&Paragraph> {
        let k = key.trim();
        self.paragraphs.iter().find(|p| p.key == k)
    }

    /// 编了段落号的单元（章和其他正文单元），按书里的顺序
    pub fn chapters(&self) -> Vec<&Unit> {
        let mut seen = Vec::new();
        for p in &self.paragraphs {
            if p.role == Role::Body && !seen.contains(&p.unit) {
                seen.push(p.unit);
            }
        }
        seen.into_iter().map(|u| &self.units[u]).collect()
    }

    pub fn body_of(&self, unit: usize) -> impl Iterator<Item = &Paragraph> {
        self.paragraphs.iter().filter(move |p| p.unit == unit && p.role == Role::Body)
    }

    /// 段内第 `at` 个字在哪一页
    pub fn page_at(&self, seq: usize, at: usize) -> Option<String> {
        let p = self.paragraphs.get(seq)?;
        let mut page = p.page.clone();
        for b in &p.breaks {
            if b.at <= at {
                page = Some(b.page.clone());
            }
        }
        page
    }

    /// 段内 `start..end` 这段文字的页码：同一页「110」，跨页「110–111」
    pub fn pages_of(&self, seq: usize, start: usize, end: usize) -> Option<String> {
        let a = self.page_at(seq, start)?;
        let b = self.page_at(seq, end.saturating_sub(1).max(start)).unwrap_or_else(|| a.clone());
        Some(if a == b { a } else { format!("{a}–{b}") })
    }

    /// 整段的页码
    pub fn paragraph_pages(&self, seq: usize) -> Option<String> {
        let len = self.paragraphs.get(seq)?.text.chars().count();
        self.pages_of(seq, 0, len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_labels() {
        assert_eq!(roman(3), "III");
        assert_eq!(roman(14), "XIV");
        assert_eq!(parse_roman("xiv"), Some(14));
        assert_eq!(parse_roman("IIII"), None);
        assert_eq!(parse_english_number("twenty-one"), Some(21));
        assert_eq!(parse_chinese_number("十一"), Some(11));
        assert_eq!(parse_chinese_number("二十三"), Some(23));
        assert_eq!(parse_chinese_number("一百零五"), Some(105));
        assert_eq!(classify("Book One"), Label::Book(Some(1)));
        assert_eq!(classify("BOOK IV"), Label::Book(Some(4)));
        assert_eq!(classify("CHAPTER III"), Label::Chapter(Some(3)));
        assert_eq!(classify("Chapter 2. Of money"), Label::Chapter(Some(2)));
        assert_eq!(classify("第一编\u{3000}论劳动生产力"), Label::Book(Some(1)));
        assert_eq!(classify("第十一章\u{3000}论地租"), Label::Chapter(Some(11)));
        assert_eq!(classify("第一部分\u{3000}由于用途"), Label::Section);
        assert_eq!(classify("PART I"), Label::Section);
        assert_eq!(classify("〔前三章导读〕"), Label::Guide);
        assert_eq!(classify("〔第四章导读〕"), Label::Guide);
        assert_eq!(classify("译者导言"), Label::Guide);
        assert_eq!(classify("Analytical Introduction"), Label::Guide);
        assert_eq!(classify("Notes to the Introduction"), Label::Notes);
        assert_eq!(classify("Footnotes"), Label::Notes);
        assert_eq!(classify("Contents"), Label::Matter);
        assert_eq!(classify("丛书总序"), Label::Matter);
        assert_eq!(classify("关于译者"), Label::Matter);
        // 斯密自己的引言是正文
        assert_eq!(classify("Introduction and Plan of the Work"), Label::Other);
        assert_eq!(classify("引言和本书计划"), Label::Other);
        assert_eq!(leading_note_marker("［1］劳动分工一词").as_deref(), Some("1"));
        assert_eq!(leading_note_marker("[12] note").as_deref(), Some("12"));
        assert_eq!(leading_note_marker("第一，工人"), None);
        assert_eq!(leading_note_marker("（1）熟练程度的提高"), None);
        assert!(page_like("Page 128") && page_like("p. 60") && page_like("第 12 页") && !page_like("Pages of history") && !page_like("Part I"));
        assert!(title_like("《国富论》（上）", "影响世界历史进程的书:国富论(套装上下册)"));
        assert!(title_like("The Wealth of Nations, Books IV-V", "The Wealth of Nations (I-V)"));
        assert!(!title_like("Introduction", "The Wealth of Nations (I-V)") && !title_like("Of Wealth", "The Wealth of Nations"));
        assert!(bare_introduction("INTRODUCTION") && !bare_introduction("Introduction and Plan of the Work"));
    }

    /// 目录项：（深度, 名字, 块）。块写成（标签, 文字）；标签后面带 `!` 的是全粗体
    type Entry<'a> = (u32, &'a str, &'a [(&'a str, &'a str)]);

    /// 合成的一本书：每个目录项一个文件
    fn synthetic(title: &str, language: &str, entries: &[Entry]) -> Text {
        let mut book = epub::Book { title: title.into(), language: language.into(), page_source: "none".into(), ..Default::default() };
        for (i, (depth, label, blocks)) in entries.iter().enumerate() {
            let file = format!("t{i}.xhtml");
            book.toc.push(epub::TocEntry { label: label.to_string(), file: file.clone(), fragment: None, depth: *depth });
            let blocks = blocks.iter().map(|(tag, text)| Block { tag: tag.trim_end_matches('!').into(), text: text.to_string(), emphatic: tag.ends_with('!'), ..Default::default() }).collect();
            book.docs.push(epub::Doc { file, blocks, loose_ids: Vec::new() });
        }
        from_book(&book, None)
    }

    fn body_units(t: &Text) -> Vec<(String, usize)> {
        t.chapters().iter().map(|u| (u.key.clone(), t.body_of(u.index).count())).collect()
    }

    /// 两本真实 EPUB 的目录是这两种样子（真书目录的归类问题）；文字是合成的
    #[test]
    fn omnibus_tables_of_contents() {
        // 平铺的目录（篇、章、注释的小目录都在同一层），书前有分册的书名页和编者的导读
        let en = synthetic(
            "A Treatise (I-V)",
            "en",
            &[
                (1, "A Treatise, Books IV-V", &[("p", "The author was born in a small town."), ("p", "A TREATISE")]),
                (2, "Contents", &[("p", "Book IV")]),
                (2, "Preface", &[("p", "This edition follows the text of 1776.")]),
                (2, "Introduction", &[("h3", "Introduction"), ("p", "The editor explains the plan of the last two books."), ("p", "He also explains the notes.")]),
                (2, "A Treatise Books IV–V", &[("p", "A TREATISE")]),
                (2, "Contents", &[("p", "Chapter I")]),
                (2, "Book IV", &[("h2", "BOOK IV"), ("p", "Of Systems of political Economy"), ("p", "Political economy proposes two distinct objects."), ("p", "Different ages have given occasion to two systems.")]),
                (2, "Chapter I", &[("h2", "CHAPTER I"), ("p", "That wealth consists in money is a popular notion."), ("table", "Years\tPrice\n1202\t12"), ("p", "A rich country is supposed to abound in money.")]),
                (2, "Chapter II", &[("h2", "CHAPTER II"), ("p", "High duties restrain importation.")]),
                (2, "Book V", &[("h2", "BOOK V")]),
                (2, "Chapter I", &[("h2", "CHAPTER I"), ("p", "The first duty of the sovereign is defence.")]),
                (2, "Appendix", &[("p", "An account of bounties paid.")]),
                (2, "Index", &[("p", "Bounties, 12")]),
                (2, "Footnotes", &[("h2", "Footnotes")]),
                (2, "Chapter I", &[("p", "Chapter I")]),
                (2, "Page 60", &[("p", "See the first book.")]),
                (2, "Page 77", &[("p", "Lowndes, p. 5.")]),
                (2, "Chapter V", &[("p", "Chapter V")]),
                (2, "Page 97", &[("p", "See the tracts on the corn trade.")]),
            ],
        );
        // 只有篇的引言、各章和附录是正文；表格整张算一段
        assert_eq!(body_units(&en), [("IV".to_string(), 2), ("IV.i".into(), 3), ("IV.ii".into(), 1), ("V.i".into(), 1), ("V.U2".into(), 1)]);
        let kind = |t: &Text, label: &str| -> Vec<UnitKind> { t.units.iter().filter(|u| u.label == label).map(|u| u.kind).collect() };
        assert_eq!(kind(&en, "Introduction"), [UnitKind::Guide]);
        assert_eq!(kind(&en, "A Treatise, Books IV-V"), [UnitKind::Container]);
        assert_eq!(kind(&en, "A Treatise Books IV–V"), [UnitKind::Matter]);
        assert_eq!(kind(&en, "Page 60"), [UnitKind::Notes]);
        // 脚注目录里夹着的章名是注释，不是又一个第一章
        assert_eq!(kind(&en, "Chapter I"), [UnitKind::Chapter, UnitKind::Chapter, UnitKind::Notes]);
        assert_eq!(kind(&en, "Chapter V"), [UnitKind::Notes]);
        let role = |t: &Text, needle: &str| t.paragraphs.iter().find(|p| p.text.contains(needle)).map(|p| p.role);
        assert_eq!(role(&en, "born in a small town"), Some(Role::Matter));
        assert_eq!(role(&en, "The editor explains"), Some(Role::Guide));
        assert_eq!(role(&en, "Of Systems of political Economy"), Some(Role::Heading));
        assert_eq!(role(&en, "Lowndes"), Some(Role::Note));
        assert_eq!(role(&en, "Years\tPrice"), Some(Role::Body));
        assert_eq!(en.paragraph("IV.i.2").map(|p| p.text.as_str()), Some("Years\tPrice\n1202\t12"));
        // 正文的段落号没有重的（v0.4 里脚注目录的「Chapter I」又编出一套 IV.i.1）
        let keys: Vec<&str> = en.paragraphs.iter().filter(|p| p.role == Role::Body).map(|p| p.key.as_str()).collect();
        assert_eq!(keys, ["IV.1", "IV.2", "IV.i.1", "IV.i.2", "IV.i.3", "IV.ii.1", "V.i.1", "V.U2.1"]);

        // 中文版：书名页是一个单元；第五编挂在第四编下面，它的第三章和附录又和它同层
        let zh = synthetic(
            "丛书:论财富(套装上下册)",
            "zh",
            &[
                (1, "《论财富》", &[("p", "一部关于财富的书。"), ("p", "名家推荐。")]),
                (1, "《论财富》（下）", &[]),
                (2, "第四编 论体系", &[("p!", "第四编 论体系")]),
                (3, "引言", &[("p!", "引言"), ("p", "政治经济学有两个目标。"), ("p", "不同的时代产生了两种体系。")]),
                (3, "第一章 论货币", &[("p!", "第一章 论货币"), ("p", "财富就是货币，这是流行的看法。"), ("p", "富国被认为货币充裕。")]),
                (3, "第五编 论收入", &[("p!", "第五编 论收入")]),
                (4, "第一章 论支出", &[("p!", "第一章 论支出"), ("p", "君主的首要职责是国防。")]),
                (3, "第三章 论公债", &[("p!", "第三章 论公债"), ("p", "公债的积累。")]),
                (3, "附录", &[("p!", "附录"), ("p", "奖金的账目。")]),
            ],
        );
        assert_eq!(body_units(&zh), [("IV.Intro".to_string(), 2), ("IV.i".into(), 2), ("V.i".into(), 1), ("V.iii".into(), 1), ("V.U2".into(), 1)]);
        assert_eq!(kind(&zh, "《论财富》"), [UnitKind::Matter]);
        assert_eq!(role(&zh, "名家推荐"), Some(Role::Matter));

        // 对齐：篇名下面的引言对「引言」，附录对附录；第四编第一章多一张表格，算法来对；第四编第二章译本里没有
        let a = crate::align::align(&en, &zh);
        let summary: Vec<(&str, &str, crate::align::Method)> = a.units.iter().map(|u| (u.key.as_str(), u.other_label.as_str(), u.method)).collect();
        use crate::align::Method::{Exact, Fitted, None as Missing};
        assert_eq!(summary, [("IV", "引言", Exact), ("IV.i", "第一章 论货币", Fitted), ("IV.ii", "", Missing), ("V.i", "第一章 论支出", Exact), ("V.U2", "附录", Exact)]);
        let table = en.paragraph("IV.i.2").unwrap().seq;
        assert!(a.other_of(table).is_empty());
        assert_eq!(a.other_of(en.paragraph("IV.i.3").unwrap().seq), [zh.paragraph("IV.i.2").unwrap().seq]);
    }
}
