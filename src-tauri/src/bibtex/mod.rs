//! 文献库条目 → BibTeX。用经典 BibTeX 的字段名（journal、address、year……），bibtex 和 biber 都能编；
//! 类型、字段照 Zotero 的 BibTeX 导出，和导入（`import/formats/bibtex.rs`）对得上。引用键在 `keys.rs`。

mod keys;
mod tex;
#[cfg(test)]
mod tests;

pub use keys::{Keys, Name, Row, ascii, bracket, readings, unbracketed, unsafe_char};

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use tauri::State;

use crate::AppState;
use crate::common::{Tx, err};
use crate::import::intake::{arxiv_head, arxiv_id};
use crate::library::{self, Scope};
use crate::text::{normalize_doi, parse_date};

/// 字段名要原样写的（BibTeX 和 biber 都按字面读，不能转义）
const VERBATIM: &[&str] = &["doi", "url", "eprint", "pdf", "urlraw", "verba", "verbb", "verbc"];

/// 经典 BibTeX 装不下、读回要用的：原来的类型。样式都不认识它，不影响排印。`@misc` 上是网页、预印本；
/// 学位论文上有它，是说学位没写、`type` 只是占位的（[`NO_DEGREE`]）
pub const TYPE_FIELD: &str = "pithtype";
/// 学位没写的论文在 `type` 里写这个：不写的话，样式照条目类型印成「博士论文」
pub const NO_DEGREE: &str = "Thesis";

/// 署名里算作者的：CSL 归到 author 的，加上影视、录音这些没有「作者」的类型的主创
fn is_author(item_type: &str, role: &str) -> bool {
    crate::word::csl::csl_role(role) == "author"
        || match item_type {
            "film" | "videoRecording" | "tvBroadcast" | "radioBroadcast" => role == "director",
            "audioRecording" => role == "performer",
            _ => false,
        }
}

struct Creator {
    role: String,
    family: Option<String>,
    given: Option<String>,
    literal: Option<String>,
}

/// 写一条要用的全部东西
pub struct Entry {
    item_type: String,
    fields: BTreeMap<String, String>,
    creators: Vec<Creator>,
    tags: Vec<String>,
    doi: Option<String>,
    date_sort: Option<String>,
    date_raw: Option<String>,
}

pub fn load(c: &Connection, id: i64) -> Result<Entry, String> {
    let (item_type, doi, date_sort, date_raw) = c
        .prepare_cached("SELECT item_type, doi, date_sort, date_raw FROM items WHERE id = ?1")
        .and_then(|mut s| s.query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))))
        .map_err(err)?;
    let creators = c
        .prepare_cached("SELECT role, family, given, literal FROM creators WHERE item_id = ?1 ORDER BY position")
        .and_then(|mut s| s.query_map([id], |r| Ok(Creator { role: r.get(0)?, family: r.get(1)?, given: r.get(2)?, literal: r.get(3)? }))?.collect())
        .map_err(err)?;
    let tags = c
        .prepare_cached("SELECT t.name FROM item_tags it JOIN tags t ON t.id = it.tag_id WHERE it.item_id = ?1 ORDER BY t.name")
        .and_then(|mut s| s.query_map([id], |r| r.get(0))?.collect())
        .map_err(err)?;
    Ok(Entry { item_type, fields: crate::fields::load(c, id)?, creators, tags, doi, date_sort, date_raw })
}

/// 库里没有的：报告里写的那段著录文字整段放进题名，不猜字段。不放 `note`：gbt7714 不印它，文献就丢了；
/// 外面多一层花括号，样式不改大小写
pub fn verbatim_entry(key: &str, entry: &str) -> String {
    format!("@misc{{{key},\n\ttitle = {{{{{}}}}},\n}}\n", tex::text(entry))
}

fn thesis_kind(kind: &str) -> &'static str {
    let lower = kind.to_lowercase();
    let words: Vec<String> = lower.split_whitespace().map(|w| w.replace('.', "")).collect();
    let below = ["master", "硕士", "碩士", "bachelor", "学士", "學士", "本科"].iter().any(|w| lower.contains(w))
        || words.iter().any(|w| matches!(w.as_str(), "ma" | "msc" | "ms" | "mphil" | "mba" | "mres" | "ba" | "bsc" | "meng" | "med" | "llm"));
    if below { "mastersthesis" } else { "phdthesis" }
}

impl Entry {
    fn first(&self, names: &[&str]) -> Option<&str> {
        names.iter().filter_map(|n| self.fields.get(*n)).map(|v| v.trim()).find(|v| !v.is_empty())
    }

    fn kind(&self) -> &'static str {
        match self.item_type.as_str() {
            "journalArticle" | "magazineArticle" | "newspaperArticle" => "article",
            "book" => "book",
            "bookSection" => "incollection",
            "conferencePaper" => "inproceedings",
            "thesis" => thesis_kind(self.first(&["thesisType"]).unwrap_or("")),
            "report" => "techreport",
            "manuscript" => "unpublished",
            "patent" => "patent",
            _ => "misc",
        }
    }

    pub fn render(&self, key: &str) -> String {
        let kind = self.kind();
        let mut out = Out::default();
        out.title("title", self.first(crate::fields::TITLE_FIELDS));
        out.title("shorttitle", self.first(&["shortTitle"]));
        self.people(&mut out);
        let container = self.first(crate::fields::CONTAINER_FIELDS);
        let publisher = self.first(&["publisher", "university", "institution", "company", "label", "distributor", "studio", "network", "repository", "organization"]);
        let event = self.first(&["conferenceName", "meetingName"]);
        let series = if self.item_type == "journalArticle" { &["series"][..] } else { &["series", "seriesTitle"] };
        match kind {
            "article" => out.text("journal", container),
            "incollection" => out.title("booktitle", container),
            "inproceedings" => {
                let proceedings = self.first(&["proceedingsTitle", "publicationTitle"]);
                out.title("booktitle", proceedings.or(event));
                out.text("eventtitle", event.filter(|_| proceedings.is_some()));
            }
            _ => {}
        }
        out.text("shortjournal", self.first(&["journalAbbreviation"]).filter(|_| kind == "article"));
        out.title("series", self.first(series));
        out.text("edition", self.first(&["edition"]));
        out.text("volume", self.first(&["volume", "codeVolume", "reporterVolume"]));
        out.text("volumes", self.first(&["numberOfVolumes"]));
        let number = self.first(&["reportNumber", "issue", "seriesNumber", "patentNumber", "number", "billNumber", "docketNumber", "publicLawNumber", "episodeNumber"]);
        out.text("number", number);
        out.text("chapter", self.first(&["section"]));
        if let Some(p) = self.first(&["pages", "codePages", "firstPage"]) {
            out.raw("pages", tex::pages(p));
        }
        out.text("pagetotal", self.first(&["numPages"]));
        out.text("version", self.first(&["versionNumber"]));
        let default_type = match kind { "phdthesis" => "PhD thesis", "mastersthesis" => "Master's thesis", _ => "" };
        let types = ["thesisType", "reportType", "genre", "websiteType", "letterType", "manuscriptType", "mapType", "presentationType", "postType", "type"];
        let named = self.first(&types);
        let no_degree = self.item_type == "thesis" && named.is_none();
        out.title("type", named.or(no_degree.then_some(NO_DEGREE)).filter(|t| *t != default_type));
        out.text(match kind { "phdthesis" | "mastersthesis" => "school", "techreport" => "institution", _ => "publisher" }, publisher);
        if kind == "misc" {
            // 经典样式的 @misc 只印 howpublished：标准放编号，预印本放 arXiv 号，其余放出处
            let how = match self.item_type.as_str() {
                "standard" => number,
                "preprint" => self.first(&["archiveID"]).or(publisher),
                _ => None,
            };
            out.text("howpublished", self.first(&["bibtex:howpublished"]).or(how).or(container).or(event).or(publisher));
        }
        if self.item_type == "preprint" && let Some(id) = self.first(&["archiveID"]).and_then(arxiv_head) {
            out.arxiv(id);
        }
        if no_degree || matches!(self.item_type.as_str(), "webpage" | "preprint") {
            out.text(TYPE_FIELD, Some(&self.item_type));
        }
        out.text("address", self.first(&["place"]));
        out.text("assignee", self.first(&["assignee"]));
        out.text("nationality", self.first(&["country"]));
        self.date(&mut out);
        let doi = self.first(&["DOI"]).and_then(normalize_doi).or_else(|| self.doi.clone());
        out.verbatim("doi", doi.as_deref().or_else(|| self.first(&["DOI"])));
        out.verbatim("url", self.first(&["url"]));
        out.text("urldate", self.first(&["accessDate"]).map(|d| d.get(..10).unwrap_or(d)));
        out.text("isbn", self.first(&["ISBN"]));
        out.text("issn", self.first(&["ISSN"]));
        out.text("language", self.first(&["language"]));
        out.text("copyright", self.first(&["rights"]));
        self.note(&mut out);
        // 标签自己带的逗号、分号单独括起来，和隔开标签的分得清（导入时认回来）
        let tags: Vec<String> = self.tags.iter().map(|t| tex::text(t).replace(',', "{,}").replace(';', "{;}")).collect();
        out.raw("keywords", tags.join(", "));
        out.text("abstract", self.first(&["abstractNote"]));
        // 导入时没有对应栏的原字段写回去
        for (name, value) in self.fields.iter().filter_map(|(k, v)| Some((k.strip_prefix("bibtex:")?, v))) {
            let known = matches!(name, "crossref" | "xdata" | "file" | "date" | "year" | "month" | "day" | "author" | "editor");
            let plain = name.starts_with(|c: char| c.is_ascii_lowercase()) && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
            if !known && plain {
                if VERBATIM.contains(&name) { out.verbatim(name, Some(value)) } else { out.text(name, Some(value)) }
            }
        }
        format!("@{kind}{{{key},\n{}}}\n", out.lines)
    }

    fn people(&self, out: &mut Out) {
        let mut lists: [(&str, Vec<String>); 5] = ["author", "editor", "translator", "bookauthor", "collaborator"].map(|n| (n, Vec::new()));
        for c in &self.creators {
            let at = match c.role.as_str() {
                r if is_author(&self.item_type, r) => 0,
                "editor" => 1,
                "translator" => 2,
                "bookAuthor" => 3,
                _ => 4,
            };
            lists[at].1.extend(tex::person(c.family.as_deref(), c.given.as_deref(), c.literal.as_deref()));
        }
        for (name, people) in lists {
            out.raw(name, people.join(" and "));
        }
    }

    fn date(&self, out: &mut Out) {
        const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
        let parts = parse_date(self.date_sort.as_deref().unwrap_or(""));
        let Some(year) = parts.year else { return out.text("year", self.date_raw.as_deref()) };
        out.raw("year", year.to_string());
        if let Some(m) = parts.month {
            // 不加花括号：是样式里定义好的缩写，各语言自己换
            out.line("month", MONTHS[m as usize - 1]);
        }
        if let Some(d) = parts.day {
            out.raw("day", d.to_string());
        }
    }

    /// 「额外」：引用键、DOI 已经写在别处；arXiv 号、文摘库的编号拆成单独的字段
    fn note(&self, out: &mut Out) {
        const IDS: [(&str, &str); 5] = [("pmid", "pmid"), ("pmcid", "pmcid"), ("mr", "mrnumber"), ("zbl", "zmnumber"), ("lccn", "lccn")];
        let mut rest = Vec::new();
        // `eprint` 只装得下一个，读回时预印本的算 `archiveID`：已经有主的，「额外」里的 arXiv 号照原样留在 `note`
        let own = self.first(&["archiveID"]).and_then(arxiv_head).filter(|_| self.item_type == "preprint");
        let mut taken = self.first(&["bibtex:eprint"]).is_some() || (self.item_type == "preprint" && self.first(&["archiveID"]).is_some());
        for line in self.first(&["extra"]).unwrap_or("").lines().map(str::trim).filter(|l| !l.is_empty()) {
            let (k, v) = line.split_once(':').map_or(("", ""), |(k, v)| (k.trim(), v.trim()));
            let k = k.to_ascii_lowercase();
            if k == "citation key" || (k == "doi" && self.doi.is_some()) {
                continue;
            }
            match IDS.iter().find(|(name, _)| *name == k) {
                Some((_, field)) if !v.is_empty() => out.text(field, Some(v)),
                _ => match arxiv_line(v).filter(|(id, _)| k == "arxiv" && (!taken || own == Some(*id))) {
                    Some((id, class)) => {
                        // 写过的不重写：自己的号已经在上面了
                        out.arxiv(id);
                        out.text("primaryclass", class);
                        taken = true;
                    }
                    None => rest.push(tex::text(line)),
                },
            }
        }
        out.raw("note", rest.join("\n"));
    }
}

/// 「额外」里 arXiv 那一行的号和分类：Zotero 写成 `2101.00001 [cs]`
fn arxiv_line(v: &str) -> Option<(&str, Option<&str>)> {
    if arxiv_id(v).is_some() {
        return Some((arxiv_head(v)?, None));
    }
    let (id, class) = v.strip_suffix(']')?.split_once(" [")?;
    (arxiv_id(id).is_some() && !class.contains(['[', ']', ' '])).then_some((arxiv_head(id)?, Some(class)))
}

#[derive(Default)]
struct Out {
    lines: String,
    names: BTreeSet<String>,
}

impl Out {
    fn line(&mut self, name: &str, value: &str) {
        if self.names.insert(name.to_string()) {
            self.lines.push_str(&format!("\t{name} = {value},\n"));
        }
    }
    /// 转好了的值；空的不写，写过的不重写
    fn raw(&mut self, name: &str, value: String) {
        if !value.trim().is_empty() {
            self.line(name, &format!("{{{}}}", value.trim()));
        }
    }
    fn text(&mut self, name: &str, value: Option<&str>) {
        self.raw(name, tex::text(value.unwrap_or("")));
    }
    fn title(&mut self, name: &str, value: Option<&str>) {
        self.raw(name, tex::title(value.unwrap_or("")));
    }
    fn verbatim(&mut self, name: &str, value: Option<&str>) {
        self.raw(name, tex::verbatim(value.unwrap_or("")));
    }
    /// arXiv 自己给的 BibTeX 也这么写；biber 当 `eprinttype`
    fn arxiv(&mut self, id: &str) {
        self.verbatim("eprint", Some(id));
        self.text("archiveprefix", Some("arXiv"));
    }
}

/// 几条合成一份 .bib，按条目编号排，重复导出逐字节一样
pub fn export(c: &Connection, ids: &[i64]) -> Result<String, String> {
    let keys = Keys::load(c)?;
    let ids: BTreeSet<i64> = ids.iter().copied().collect();
    let entries = ids.into_iter().map(|id| Ok(load(c, id)?.render(keys.get(id).unwrap_or("ref")))).collect::<Result<Vec<_>, String>>()?;
    Ok(entries.join("\n"))
}

/// 文献库的右键「导出 BibTeX」：选中的几条，或一个集合（和列表里点开它看到的一样）。写到站主在系统对话框里选的地方。
#[tauri::command(async)]
pub fn bibtex_export(state: State<AppState>, path: String, ids: Vec<i64>, scope: Option<Scope>) -> Result<usize, String> {
    export_to(&state, &PathBuf::from(path), ids, scope)
}

pub(crate) fn export_to(state: &AppState, path: &Path, ids: Vec<i64>, scope: Option<Scope>) -> Result<usize, String> {
    let (text, n) = state.with_db(|c| {
        let c = &*Tx::begin(c)?;
        let ids = match scope {
            Some(scope) => library::items_list(c, &library::ListQuery::of(scope))?.into_iter().filter(|r| r.kind == "item").map(|r| r.id).collect(),
            None => ids,
        };
        Ok((export(c, &ids)?, ids.len()))
    })?;
    if n == 0 {
        return Err("没有文献可导出。".into());
    }
    // 选的是软链接就写它指的那份，不把链接换成文件；指的不在就不写
    let path = if path.is_symlink() { path.canonicalize().map_err(|_| "选的是失效的链接，请换个位置。")? } else { path.to_path_buf() };
    // 换名会绕过只读，先试一下能不能写
    if path.exists() && std::fs::OpenOptions::new().write(true).open(&path).is_err() {
        return Err("选的文件是只读的，请换个位置。".into());
    }
    crate::maps::package::write_atomic(&path, text.as_bytes())?;
    Ok(n)
}
