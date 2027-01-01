//! Agent 的「补全」（工具 `pith_library_complete`）：只算提议，不写库。
//! 每条看核心字段（题名、作者、日期、刊名、卷、期、页、DOI）：
//! - 缺的：联网查到的补上（`metadata.enabled` 关着只做本地的）；查不到的用 PDF 属性的题名、第一页上的 DOI；
//! - 有的：和 PDF 第一页对，题名、年份对不上、查到的那个在第一页上的，换成查到的；刊名是查到的全称的缩写的，换全称；
//! - 作者名的写法（全大写、「姓, 名」挤在一栏、缩写不带点）照规矩改；
//! - **站主改过的字段（`field_sources` 是 `user`）不提**。不调模型。
//!
//! 每项带来源（`lookup:<哪家>`、`pdf`、`rule`），真做时照它记 `field_sources`（`chat::changes::library::run_library`）。

use std::collections::BTreeMap;
use std::path::PathBuf;

use rusqlite::Connection;

use super::intake::{self, Found, Got, on_page, squash};
use crate::AppState;
use crate::edit::{self, By, CreatorInput};
use crate::metadata::net::Pacer;
use crate::text;

/// 一项提议
#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    pub item: i64,
    /// 字段名（`title` `date` `container` 是虚拟名）；作者整组是 `creators`
    pub field: String,
    pub before: Option<String>,
    pub after: Option<String>,
    pub value: Proposed,
    /// `lookup:<哪家>` / `pdf` / `rule`
    pub by: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Proposed {
    Field(String),
    /// `from`：当时的整组，写之前照它核
    Creators { from: Vec<CreatorInput>, to: Vec<CreatorInput> },
}

/// 来源标签 → 记进 `field_sources` 的
pub fn by_of(tag: &str) -> By {
    match tag.split_once(':') {
        Some(("lookup", d)) => By::of(By::LOOKUP, Some(d)),
        _ if tag == "pdf" => By::of(By::FILE, Some("pdf")),
        // 照规矩改写法：值还是原来那个来源的，只是写法换了；记成 import 一档（不被入库的 lookup 换掉，站主能改）
        _ => By::of(By::IMPORT, Some("rule")),
    }
}

/// 核心字段（虚拟名）
const CORE: [&str; 7] = ["title", "date", "container", "volume", "issue", "pages", "DOI"];

/// 一条现在的样子
struct Now {
    item_type: String,
    fields: BTreeMap<String, String>,
    creators: Vec<CreatorInput>,
    /// 字段 → 来源（真名；作者是 `creators`）
    sources: BTreeMap<String, String>,
}

impl Now {
    /// 缺作者，查到的又多过上限：不提，另外说（[`Checked::crowd`]）
    fn crowded(&self, got: &Got) -> bool {
        self.creators.is_empty() && !self.by_user(edit::CREATORS) && intake::add::creator_count(got.creators.len()).is_err()
    }

    fn real(&self, field: &str) -> Option<&'static str> {
        match field {
            "title" => Some(crate::fields::title_field(&self.fields)),
            "date" => Some(crate::fields::date_field(&self.fields)),
            "container" => crate::fields::container_field(&self.item_type, &self.fields),
            _ => None,
        }
    }

    fn get(&self, field: &str) -> Option<String> {
        let v = match self.real(field) {
            Some(r) => self.fields.get(r),
            None if ["title", "date", "container"].contains(&field) => None,
            None => self.fields.get(field),
        }?;
        let v = if field == "date" { text::split_multipart(v).1 } else { v.clone() };
        Some(v).filter(|v| !v.trim().is_empty())
    }

    /// 站主改过的
    fn by_user(&self, field: &str) -> bool {
        self.source(field) == Some(By::USER)
    }

    /// 只来自文件（文件名、标识、PDF 属性）的：查到的能换
    fn by_file(&self, field: &str) -> bool {
        self.source(field) == Some(By::FILE)
    }

    fn source(&self, field: &str) -> Option<&str> {
        let real = self.real(field).unwrap_or(field);
        self.sources.get(real).or_else(|| self.sources.get(field)).map(String::as_str)
    }
}

fn load(c: &Connection, id: i64) -> Result<Now, String> {
    let item_type: String = c.query_row("SELECT item_type FROM items WHERE id = ?1", [id], |r| r.get(0)).map_err(crate::common::err)?;
    let fields = crate::fields::load(c, id)?;
    let creators = crate::library::item_get(c, id)?.creators.into_iter().map(|x| CreatorInput { role: x.role, family: x.family, given: x.given, literal: x.literal }).collect();
    let sources = edit::sources(c, id)?.into_iter().map(|(k, (s, _))| (k, s)).collect();
    Ok(Now { item_type, fields, creators, sources })
}

/// 第一份 PDF：文件在哪、后台读好的第一页的字（只读库，库锁里调）
fn first_pdf(c: &Connection, studio: &crate::studio::Studio, id: i64) -> Option<(PathBuf, Option<String>)> {
    let aid = crate::kb::pdf::item_pdfs(c, id).ok().and_then(|v| v.first().copied())?;
    let f = crate::concept::commands::attachment_file(c, studio, aid).ok()?;
    let stored = crate::pdf::store::pages(c, &f.sha256, false).ok().flatten().and_then(|p| p.into_iter().find(|p| p.index == 1)).map(|p| p.text).filter(|t| !t.trim().is_empty());
    Some((f.path, stored))
}

/// 第一页的字（后台读好的优先；没读好读文件，不识别扫描页）和 PDF 属性的题名。读文件，库锁外面调
fn first_page(pdf: Option<(PathBuf, Option<String>)>) -> (String, Option<String>) {
    let Some((path, stored)) = pdf else { return (String::new(), None) };
    let page = stored.unwrap_or_else(|| crate::import::intake::identify::read_first_pages(&path));
    let title = engine_pdf::Document::open(&path).ok().and_then(|d| d.info().title.clone()).map(|t| t.trim().to_string()).filter(|t| crate::kb::files::pdf_title_usable(t));
    (page, title)
}


fn year(s: &str) -> Option<i32> {
    text::parse_date(s).year
}

/// 查到的那份里，和这条的虚拟名对应的值
fn found_value(g: &Got, field: &str) -> Option<String> {
    let v = match field {
        "container" => crate::fields::container_field(&g.item_type, &g.fields).and_then(|r| g.fields.get(r)).or_else(|| g.fields.get("publicationTitle")),
        f => g.fields.get(f),
    }?;
    Some(v.trim().to_string()).filter(|v| !v.is_empty())
}

/// `short` 是 `full` 的缩写（J. Synth. Stud. ↔ Journal of Synthetic Studies）
pub fn abbreviates(short: &str, full: &str) -> bool {
    const SKIP: [&str; 8] = ["of", "the", "and", "&", "in", "for", "on", "a"];
    let s: Vec<String> = short.split(|c: char| c.is_whitespace() || c == '.').filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    let f: Vec<String> = full.split(|c: char| c.is_whitespace() || c == ',' || c == ':').filter(|w| !w.is_empty()).map(str::to_lowercase).filter(|w| !SKIP.contains(&w.as_str())).collect();
    if s.is_empty() || s.len() != f.len() || short.trim().len() >= full.trim().len() || squash(short) == squash(full) {
        return false;
    }
    s.iter().zip(&f).all(|(a, b)| b.starts_with(a.as_str()))
}

/// 全是大写的拉丁字母（至少两个字母）
fn shouting(s: &str) -> bool {
    let letters: Vec<char> = s.chars().filter(|c| c.is_alphabetic()).collect();
    letters.len() >= 2 && letters.iter().all(|c| c.is_ascii_uppercase())
}

/// SMITH-JONES → Smith-Jones，O'BRIEN → O'Brien
fn title_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut start = true;
    for ch in s.chars() {
        if ch.is_alphabetic() {
            if start { out.extend(ch.to_uppercase()) } else { out.extend(ch.to_lowercase()) }
            start = false;
        } else {
            out.push(ch);
            start = true;
        }
    }
    out
}

/// 名：全大写的改成首字母大写；明写成一个个单字母的缩写补点（J R → J. R.，J.R. → J. R.）。
/// 连在一起的大写（LEI、JR）当名字，不拆成缩写（WANG, LEI 是王磊）
fn tidy_given(g: &str) -> String {
    let tokens: Vec<&str> = g.split(|c: char| c.is_whitespace() || c == '.').filter(|t| !t.is_empty()).collect();
    let initials = !tokens.is_empty() && tokens.iter().all(|t| t.chars().count() == 1 && t.chars().all(|c| c.is_ascii_uppercase()));
    if initials {
        return tokens.iter().map(|t| format!("{t}.")).collect::<Vec<_>>().join(" ");
    }
    if shouting(g) { title_case(g) } else { g.to_string() }
}

/// 机构、单位常用的词（拉丁字母的按整词比，中文的按字比）
const ORG_WORDS: [&str; 34] = [
    "university", "universidad", "universite", "universität", "institute", "institut", "college", "department", "dept", "center", "centre", "ministry", "bureau", "association", "society",
    "council", "committee", "foundation", "laboratory", "school", "academy", "agency", "office", "organization", "organisation", "group", "inc", "ltd", "llc", "corp", "corporation",
    "company", "press", "commission",
];
const ORG_CJK: [&str; 10] = ["大学", "学院", "研究所", "研究院", "中心", "委员会", "协会", "学会", "公司", "实验室"];

pub(crate) fn org_like(s: &str) -> bool {
    let low = s.to_lowercase();
    low.split(|c: char| !c.is_alphanumeric()).any(|w| ORG_WORDS.contains(&w)) || ORG_CJK.iter().any(|w| s.contains(w))
}

/// 像一个人名的一半（姓或名）：一到三个词、只有字母（带 . - '）、不像机构
fn name_part(s: &str) -> bool {
    let n = s.split_whitespace().count();
    (1..=3).contains(&n) && s.chars().all(|c| c.is_alphabetic() || c.is_whitespace() || ".-'’".contains(c)) && !org_like(s)
}

/// 一位作者照规矩改写法（拉丁字母的才改）
pub fn tidy_creator(c: &CreatorInput) -> CreatorInput {
    let mut out = c.clone();
    if let Some(l) = c.literal.as_deref().filter(|l| l.is_ascii())
        && let Some((fam, giv)) = l.split_once(',')
        && !fam.trim().is_empty()
        && !giv.trim().is_empty()
        && !giv.contains(',')
        && name_part(fam.trim())
        && name_part(giv.trim())
    {
        // 「姓, 名」挤在一栏：拆开
        out.literal = None;
        out.family = Some(fam.trim().to_string());
        out.given = Some(giv.trim().to_string());
    }
    if let Some(f) = out.family.clone().filter(|f| f.is_ascii() && shouting(f)) {
        out.family = Some(title_case(&f));
    }
    if let Some(g) = out.given.clone().filter(|g| g.is_ascii()) {
        out.given = Some(tidy_given(&g));
    }
    out
}

pub fn names(cs: &[CreatorInput]) -> Option<String> {
    let v: Vec<String> = cs
        .iter()
        .map(|c| match (&c.literal, &c.family, &c.given) {
            (Some(l), _, _) => l.clone(),
            (None, Some(f), Some(g)) => format!("{f}, {g}"),
            (None, Some(f), None) => f.clone(),
            (None, None, Some(g)) => g.clone(),
            _ => String::new(),
        })
        .filter(|s| !s.is_empty())
        .collect();
    (!v.is_empty()).then(|| v.join("; "))
}

/// 一条的提议。`looked`：联网查到的（没开、没查到是 None）；`page`、`pdf_title`：第一份 PDF 的
fn propose(id: i64, now: &Now, looked: Option<&Got>, page: &str, pdf_title: Option<&str>) -> Vec<Proposal> {
    let mut out = Vec::new();
    let tag = looked.map(|g| format!("lookup:{}", g.detail.clone().unwrap_or_else(|| "lookup".into())));
    let on_page = |v: &str| on_page(page, v);
    let mut push = |field: &str, before: Option<String>, after: String, by: String| {
        out.push(Proposal { item: id, field: field.into(), before, after: Some(after.clone()), value: Proposed::Field(after), by });
    };
    for field in CORE {
        // 站主改过的不提；这种类型没有刊名一栏的不提刊名
        if now.by_user(field) || (field == "container" && now.real(field).is_none()) {
            continue;
        }
        let have = now.get(field);
        let got = looked.and_then(|g| found_value(g, field));
        match (&have, &got) {
            (None, Some(v)) => push(field, None, v.clone(), tag.clone().unwrap_or_default()),
            (None, None) => {
                // 本地的：PDF 属性的题名、第一页上的 DOI
                let local = match field {
                    "title" => pdf_title.map(str::to_string),
                    "DOI" => intake::ids_in(page).0,
                    _ => None,
                };
                if let Some(v) = local {
                    push(field, None, v, "pdf".into());
                }
            }
            (Some(h), Some(v)) => {
                let t = tag.clone().unwrap_or_default();
                match field {
                    // 题名对不上第一页、查到的那个在第一页上；或者现在的只是文件名、贴的标识
                    "title" if squash(h) != squash(v) && ((!on_page(h) && on_page(v)) || now.by_file(field)) => push(field, have.clone(), v.clone(), t),
                    // 年份对不上第一页、查到的那年在第一页上
                    "date" if year(h) != year(v) && year(v).is_some_and(|y| page.contains(&y.to_string())) && !year(h).is_some_and(|y| page.contains(&y.to_string())) => {
                        push(field, have.clone(), v.clone(), t)
                    }
                    "container" if abbreviates(h, v) => push(field, have.clone(), v.clone(), t),
                    _ => {}
                }
            }
            (Some(_), None) => {}
        }
    }
    // 作者：没有的用查到的；有的照规矩改写法
    if !now.by_user(edit::CREATORS) {
        if now.creators.is_empty() {
            if let Some(g) = looked.filter(|g| !g.creators.is_empty() && !now.crowded(g)) {
                out.push(Proposal { item: id, field: edit::CREATORS.into(), before: None, after: names(&g.creators), value: Proposed::Creators { from: Vec::new(), to: g.creators.clone() }, by: tag.clone().unwrap_or_default() });
            }
        } else {
            let tidy: Vec<CreatorInput> = now.creators.iter().map(tidy_creator).collect();
            if tidy != now.creators {
                out.push(Proposal { item: id, field: edit::CREATORS.into(), before: names(&now.creators), after: names(&tidy), value: Proposed::Creators { from: now.creators.clone(), to: tidy }, by: "rule".into() });
            }
        }
    }
    out
}

/// 查过的一条：没有能补的时候照它说查了哪几条（2.0.3）
#[derive(Clone, Debug, PartialEq)]
pub struct Checked {
    pub item: i64,
    pub title: String,
    pub looked: Looked,
    /// 这一条提了几项
    pub proposed: usize,
    /// 有 PDF（第一页拿来对了）
    pub pdf: bool,
    /// 查到的作者多过上限，没提：有几位
    pub crowd: Option<usize>,
}

/// 这一条联网查了没有
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Looked {
    /// 查到了
    Hit,
    /// 查了，没查到（或被限流）
    Miss,
    /// 没联网（设置关着、断网）
    Off,
}

impl Checked {
    /// 给模型的一行：「条目 12《题名》：联网查到了，核心字段都齐」
    pub fn line(&self) -> String {
        let looked = match self.looked {
            Looked::Hit => "联网查到了，和库里的一样或是站主改过的",
            Looked::Miss => "联网没查到",
            Looked::Off if self.pdf => "没联网，只对了 PDF 第一页",
            Looked::Off => "没联网，也没有 PDF 可对",
        };
        self.left().unwrap_or_else(|| format!("条目 {}《{}》：{looked}", self.item, text::short(&self.title, 40)))
    }

    /// 该补却没提的，说清为什么
    pub fn left(&self) -> Option<String> {
        let why = intake::add::creator_count(self.crowd?).err()?;
        Some(format!("条目 {}《{}》的作者没补：{why}", self.item, text::short(&self.title, 40)))
    }
}

/// 没有能补的：给模型的一段，说清查了哪几条、各是什么结果；点了停的说停在哪
pub fn nothing_to_add(checked: &[Checked], stopped: bool) -> String {
    let lines: Vec<String> = checked.iter().take(20).map(|c| format!("- {}", c.line())).collect();
    let more = if checked.len() > 20 { format!("\n- ……还有 {} 条", checked.len() - 20) } else { String::new() };
    let head = if stopped { format!("停了，查了前 {} 条", checked.len()) } else { format!("查了 {} 条", checked.len()) };
    format!("{head}，没有能补的（站主改过的字段不动）：\n{}{more}", lines.join("\n"))
}

/// 只要提议的（测试用）
#[cfg(test)]
pub fn plan(state: &AppState, items: &[i64], cancelled: &dyn Fn() -> bool) -> Result<Vec<Proposal>, String> {
    plan_checked(state, items, cancelled).map(|(p, _)| p)
}

/// 算这几条的提议（`items` 空 = 最近入库的那一批），连同查过的每一条。联网在库锁外面做；每条之前看 `cancelled`，点了停就交回已经算出来的
pub fn plan_checked(state: &AppState, items: &[i64], cancelled: &dyn Fn() -> bool) -> Result<(Vec<Proposal>, Vec<Checked>), String> {
    let ids = if items.is_empty() { state.with_db(|c| intake::last_batch_items(c))? } else { items.to_vec() };
    if ids.is_empty() {
        return Err("最近没有入库的一批；要补哪几条，items 写条目号（pith_library_search 给的）。".into());
    }
    let enabled = state.with_db(|c| Ok(crate::metadata::settings_get(c)?.enabled == Some(true)))?;
    let mut http = enabled.then(|| intake::http_for(state, &mut None));
    let mut pacer = Pacer::default();
    let mut out = Vec::new();
    let mut checked = Vec::new();
    for id in ids.into_iter().take(50) {
        if cancelled() {
            break;
        }
        let (now, pdf) = state.with_db(|c| {
            let deleted: Option<String> = c.query_row("SELECT deleted_at FROM items WHERE id = ?1", [id], |r| r.get(0)).map_err(|_| format!("文献库里没有条目 {id}。"))?;
            if deleted.is_some() {
                return Err(format!("条目 {id} 在回收站里，先请站主拿回来再补。"));
            }
            Ok((load(c, id)?, first_pdf(c, &crate::studio::resolve(c, &state.paths.root), id)))
        })?;
        let has_pdf = pdf.is_some();
        let (page, pdf_title) = first_page(pdf);
        let looked = match &http {
            Some(h) => {
                let mut f = found_of(&now, &page);
                match intake::fetch(h.as_ref(), &mut pacer, &mut f) {
                    Ok(got) => got,
                    // 断网：这一次后面的都不再联网（每条各等一次超时要好几分钟），只做本地的
                    Err(crate::metadata::net::NetError::Offline(_)) => {
                        http = None;
                        None
                    }
                    // 查不到、限流：这一条只做本地的
                    Err(_) => None,
                }
            }
            None => None,
        };
        let proposals = propose(id, &now, looked.as_ref(), &page, pdf_title.as_deref());
        checked.push(Checked {
            item: id,
            title: now.get("title").unwrap_or_else(|| "没有题名".into()),
            looked: match (&http, &looked) {
                (_, Some(_)) => Looked::Hit,
                (Some(_), None) => Looked::Miss,
                (None, None) => Looked::Off,
            },
            proposed: proposals.len(),
            pdf: has_pdf,
            crowd: looked.as_ref().filter(|g| now.crowded(g)).map(|g| g.creators.len()),
        });
        out.extend(proposals);
    }
    Ok((out, checked))
}

/// 拿这条现在的样子去查：DOI / arXiv / ISBN，没有就靠题名（Crossref 认）
fn found_of(now: &Now, page: &str) -> Found {
    let doi = now.get("DOI").and_then(|d| text::normalize_doi(&d)).or_else(|| intake::ids_in(page).0);
    let arxiv = ["archiveID", "url", "extra"].iter().find_map(|k| intake::arxiv_of(k, now.fields.get(*k)?));
    let isbn = now.fields.get("ISBN").and_then(|i| text::normalize_isbn(i));
    let mut record = Got { item_type: now.item_type.clone(), creators: now.creators.clone(), ..Default::default() };
    for f in ["title", "date"] {
        if let Some(v) = now.get(f) {
            record.fields.insert(f.into(), v);
        }
    }
    Found { doi, arxiv, isbn, record: Some(record), ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_arxiv_number_of_another_paper_is_not_looked_up() {
        let arxiv = |field: &str, v: &str| {
            let now = Now { item_type: "document".into(), fields: [(field.to_string(), v.to_string())].into(), creators: Vec::new(), sources: BTreeMap::new() };
            found_of(&now, "").arxiv
        };
        assert_eq!(arxiv("extra", "Related work: arXiv:2101.00001"), None);
        assert_eq!(arxiv("extra", "Citation Key: a\narXiv:2101.00001 [cs]").as_deref(), Some("2101.00001"));
        assert_eq!(arxiv("url", "https://arxiv.org/abs/2101.00001v2").as_deref(), Some("2101.00001"));
    }

    fn cr(family: Option<&str>, given: Option<&str>, literal: Option<&str>) -> CreatorInput {
        CreatorInput { role: "author".into(), family: family.map(Into::into), given: given.map(Into::into), literal: literal.map(Into::into) }
    }

    #[test]
    fn creator_names_are_tidied_by_rule() {
        assert_eq!(tidy_creator(&cr(Some("SMITH-JONES"), Some("JOHN"), None)), cr(Some("Smith-Jones"), Some("John"), None));
        assert_eq!(tidy_creator(&cr(Some("O'BRIEN"), Some("J R"), None)), cr(Some("O'Brien"), Some("J. R."), None));
        assert_eq!(tidy_creator(&cr(Some("Lee"), Some("J.R."), None)), cr(Some("Lee"), Some("J. R."), None));
        assert_eq!(tidy_creator(&cr(None, None, Some("Doe, Jane"))), cr(Some("Doe"), Some("Jane"), None));
        // 连在一起的大写是名字，不是缩写
        assert_eq!(tidy_creator(&cr(None, None, Some("WANG, LEI"))), cr(Some("Wang"), Some("Lei"), None));
        assert_eq!(tidy_creator(&cr(Some("WANG"), Some("LEI"), None)), cr(Some("Wang"), Some("Lei"), None));
        // 机构名里的逗号不拆
        assert_eq!(tidy_creator(&cr(None, None, Some("University of California, Berkeley"))), cr(None, None, Some("University of California, Berkeley")));
        assert_eq!(tidy_creator(&cr(None, None, Some("Pew Research Center, Inc."))), cr(None, None, Some("Pew Research Center, Inc.")));
        // 中文名、机构不动
        assert_eq!(tidy_creator(&cr(None, None, Some("王小明"))), cr(None, None, Some("王小明")));
        assert_eq!(tidy_creator(&cr(Some("Lee"), Some("Anna"), None)), cr(Some("Lee"), Some("Anna"), None));
    }

    #[test]
    fn placeholder_title_gives_way_to_lookup() {
        let now = |src: &str| Now {
            item_type: "book".into(),
            fields: BTreeMap::from([("title".to_string(), "ISBN 9780262035613".to_string())]),
            creators: Vec::new(),
            sources: BTreeMap::from([("title".to_string(), src.to_string())]),
        };
        let got = Got { item_type: "book".into(), fields: BTreeMap::from([("title".to_string(), "Deep Learning".to_string())]), creators: Vec::new(), detail: Some("openlibrary".into()) };
        let title = |n: &Now| propose(1, n, Some(&got), "", None).into_iter().find(|p| p.field == "title").and_then(|p| p.after);
        // 题名只是贴的标识（来源 file）：换成查到的
        assert_eq!(title(&now(By::FILE)).as_deref(), Some("Deep Learning"));
        // 导入、模型给的：第一页没证据就不换；站主写的永远不提
        assert_eq!(title(&now(By::IMPORT)), None);
        assert_eq!(title(&now(By::USER)), None);
    }

    #[test]
    fn journal_abbreviations_are_recognised() {
        assert!(abbreviates("J. Synth. Stud.", "Journal of Synthetic Studies"));
        assert!(abbreviates("Phys Rev", "Physical Review"));
        assert!(!abbreviates("Nature", "Nature"));
        assert!(!abbreviates("J. Synth. Stud.", "Journal of Something Else"));
    }
}
