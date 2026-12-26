//! 文献入库：PDF 自带的题录（XMP、文档信息）。里面常是排版软件填的，洗过才用；编号只当线索，联网查到、题名对得上才认。

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::lookup::{printed, squash};
use super::{Got, Ids, creator_of, ids_in};
use crate::text;

/// 从哪读到的
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum From {
    #[default]
    Xmp,
    Info,
}

/// PDF 里写着的，原样的字
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Raw {
    pub title: Option<(String, From)>,
    /// 一位一个
    pub creators: Vec<(String, From)>,
    pub doi: Option<(String, From)>,
    pub date: Option<(String, From)>,
    pub journal: Option<(String, From)>,
}

/// 引擎按 XMP、文档信息的顺序给候选，保留来源供清洗时取舍。
pub fn read(path: &Path) -> Raw {
    let Ok(doc) = engine_pdf::Document::open(path) else { return Raw::default() };
    let bib = doc.bibliography();
    let usable = |v: &engine_pdf::BibliographicValue| !v.suspect;
    let sourced = |v: engine_pdf::BibliographicValue| {
        let from = if v.source.starts_with("Info:") { From::Info } else { From::Xmp };
        (v.value, from)
    };
    Raw {
        title: bib.title.into_iter().find(usable).map(sourced),
        creators: bib.authors.into_iter().filter(usable).map(sourced).collect(),
        doi: bib.doi.into_iter().find(usable).map(sourced),
        // 引擎也收录制作时间，先按字段名筛出出版日期。
        date: bib.date.into_iter().filter(usable).find(|v| {
            matches!(v.source.to_ascii_lowercase().as_str(), "prism:publicationdate" | "prism:coverdate" | "dc:date")
                && publication_date(&v.value)
        }).map(sourced),
        journal: bib.journal.into_iter().find(usable).map(sourced),
    }
}

/// 文档信息里用得上的：XMP 里没有的（或洗掉了的）从这里补
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    title: Option<String>,
    author: Option<String>,
    /// 题名、主题、关键词里写着的编号
    ids: Ids,
}

impl Info {
    pub fn of(info: &engine_pdf::edit::Info) -> Info {
        let texts: Vec<&str> = info.title.iter().chain(&info.subject).chain(&info.keywords).map(String::as_str).collect();
        let (doi, arxiv, isbn) = ids_in(&texts.join("\n"));
        Info { title: info.title.clone(), author: info.author.clone(), ids: Ids { doi, arxiv, isbn } }
    }
}

/// 联网核对编号用的：还没核过的编号，和拿来对的题名、刊名
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Hint {
    /// XMP 里的
    pub doi: Option<String>,
    /// 文档信息里的
    pub info: Ids,
    pub title: Option<String>,
    pub journal: Option<String>,
}

impl Hint {
    /// 查到的是不是这一篇：题名和自带的一样（差一个副标题也算），或印在前两页上。题名就是刊名的不算
    pub fn fits(&self, page: &str, found: &Got) -> bool {
        let Some(title) = found.fields.get("title") else { return false };
        let got = squash(title);
        if got.is_empty() || self.journal.as_deref().is_some_and(|j| squash(j) == got) {
            return false;
        }
        self.title.as_deref().is_some_and(|own| super::lookup::same_title(own, title)) || printed(page, title)
    }
}

/// 洗过的：能补进条目的（来源是 `file`，最低）和核对编号用的。XMP 先，洗完还缺题名、作者的看文档信息。`stem`：文件名（不带扩展名）
pub fn clean(raw: Raw, info: Info, stem: &str) -> (Got, Hint) {
    let mut got = Got::default();
    let journal = raw.journal.map(|(j, _)| one_line(&j)).filter(|j| j.chars().count() >= 2 && !by_software(j));
    let usable = |t: String| Some(one_line(&t)).filter(|t| title_usable(t, stem) && journal.as_deref().is_none_or(|j| squash(j) != squash(t)));
    let title = raw.title.and_then(|(t, _)| usable(t)).or_else(|| info.title.and_then(usable));
    // 文档信息里的作者：题名不能用时多半也是排版软件写的
    let mut names = raw.creators;
    if !names.iter().any(|(_, from)| *from == From::Info) && let Some(author) = info.author {
        names.extend(author.split([';', '；', '、']).map(|a| (a.to_string(), From::Info)));
    }
    for source in [From::Xmp, From::Info] {
        if source == From::Info && title.is_none() {
            break;
        }
        let all: Option<Vec<_>> = names.iter().filter(|(_, from)| *from == source).map(|(a, _)| one_line(a)).filter(|a| person(a)).map(|a| people(&a)).collect();
        // 有一栏分不清是几个人，这一份名单就都不要：缺作者会去别处找，错的不会
        got.creators = all.unwrap_or_default().concat().iter().map(|a| creator_of(a)).collect();
        if !got.creators.is_empty() {
            break;
        }
    }
    // 文档信息里的日期是做成 PDF 的那天，不是出版日期
    let date = raw.date.filter(|(_, from)| *from == From::Xmp).map(|(d, _)| d.trim().to_string()).filter(|d| publication_date(d));
    if journal.is_some() {
        got.item_type = "journalArticle".into();
    }
    for (k, v) in [("title", &title), ("date", &date), ("container", &journal)] {
        if let Some(v) = v {
            got.fields.insert(k.into(), v.clone());
        }
    }
    let doi = raw.doi.and_then(|(d, _)| text::normalize_doi(&d));
    (got, Hint { doi, info: info.ids, title, journal })
}

fn publication_date(s: &str) -> bool {
    text::parse_date(s).year.is_some_and(|y| (1500..=2100).contains(&y))
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 几个人写在一栏里的拆开（「Ann Hill, Bo Lake and Cy Dale」「张三，李四」）；分不清是几个人的是 `None`
fn people(a: &str) -> Option<Vec<String>> {
    let han = |s: &str| (2..=4).contains(&s.chars().count()) && s.chars().all(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
    let full = |s: &str| han(s) || ((2..=3).contains(&s.split(' ').count()) && s.split(' ').all(|w| w.chars().next().is_some_and(char::is_uppercase)));
    let list = a.replace('，', ",").replace(" and ", ",").replace(" & ", ",");
    let parts: Vec<String> = list.split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
    let commas = a.matches([',', '，']).count();
    if parts.len() < 2 {
        return Some(vec![a.to_string()]);
    }
    // 「García Márquez, Gabriel José」和「Ann Hill, Bo Lake」一个样子
    if commas == 1 && !a.contains(" and ") && !a.contains(" & ") && !parts.iter().all(|p| han(p)) && parts.iter().all(|p| full(p)) {
        return None;
    }
    if parts.iter().all(|p| full(p)) {
        return Some(parts);
    }
    // 「姓, 名」「姓, 名, Jr.」和名字里带 and 的机构照旧是一个
    let one = commas == 0 || (parts.len() == 2 && commas == 1) || (parts.len() == 3 && commas == 2 && crate::metadata::net::is_suffix(&parts[2]));
    one.then(|| vec![a.to_string()])
}

/// 模板、软件自己填的题名
const BLANK_TITLES: [&str; 14] =
    ["title", "document", "manuscript", "template", "article", "paper", "main", "标题", "题目", "文档", "论文", "powerpoint presentation", "powerpoint 演示文稿", "幻灯片 1"];

fn title_usable(t: &str, stem: &str) -> bool {
    let low = t.to_lowercase();
    // 一个西文词、和文件名一样，或带数字、下划线的（「ms_final2」）：是文件名
    let one_word = t.is_ascii() && !t.contains(' ');
    let file_name = one_word && (t.eq_ignore_ascii_case(stem.trim()) || t.contains(|c: char| c == '_' || c.is_ascii_digit()));
    crate::kb::files::pdf_title_usable(t) && !file_name && !BLANK_TITLES.contains(&low.as_str()) && !by_software(t)
}

/// 软件、网站自己署的名（「CNKI」「Adobe InDesign」）
fn by_software(s: &str) -> bool {
    const NAMES: [&str; 13] =
        ["cnki", "ttkn", "microsoft", "adobe", "acrobat", "indesign", "latex", "pdftex", "wps", "ghostscript", "distiller", "quarkxpress", "arbortext"];
    let low = s.to_lowercase();
    // 只在短的里认：正经题名里也会提到这些
    s.chars().count() <= 40 && low.split(|c: char| !c.is_alphanumeric()).any(|w| NAMES.contains(&w)) || ["中国知网", "知网", "万方数据", "维普资讯"].contains(&low.as_str())
}

fn person(a: &str) -> bool {
    const NOBODY: [&str; 15] =
        ["administrator", "admin", "user", "owner", "author", "authors", "unknown", "anonymous", "root", "作者", "未知", "用户", "佚名", "微软用户", "微软中国"];
    a.chars().any(char::is_alphabetic) && !a.contains(|c: char| c.is_ascii_digit()) && !NOBODY.contains(&a.to_lowercase().as_str()) && !by_software(a)
}
