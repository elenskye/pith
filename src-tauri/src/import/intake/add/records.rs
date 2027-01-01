//! 已核实的题录只解析、校验、查重，不进联网补全。只读显式给的 file，不跟随题录里的链接。
use super::*;
use crate::import::formats::{self, Format};
use serde_json::Value;

pub fn creators(value: &Value, ty: &str) -> Result<Vec<CreatorInput>, String> {
    let group = creator_list(value)?;
    validate_creators(&group, ty)?;
    Ok(group)
}

/// 只读出名单，合不合类型另核（[`validate_creators`]）
pub fn creator_list(value: &Value) -> Result<Vec<CreatorInput>, String> {
    let list = value.as_array().ok_or("creators 要写数组，清空写 []。")?;
    let mut group = Vec::new();
    for (i, person) in list.iter().enumerate() {
        let part = |key: &str| -> Result<Option<String>, String> {
            let Some(v) = person.get(key) else { return Ok(None) };
            let s = v.as_str().ok_or_else(|| format!("creators 第 {} 人的 {key} 要写文字。", i + 1))?.trim();
            Ok((!s.is_empty()).then(|| s.to_string()))
        };
        let role = if person.get("role").is_some() { part("role")?.unwrap_or_default() } else { "author".into() };
        group.push(CreatorInput { role, family: part("family")?, given: part("given")?, literal: part("name")? });
    }
    creator_count(group.len())?;
    Ok(group)
}

fn valid_role(role: &str, ty: &str) -> bool {
    match role {
        "author" | "contributor" => true,
        "editor" => matches!(ty, "book" | "bookSection" | "conferencePaper" | "journalArticle" | "dictionaryEntry" | "encyclopediaArticle" | "document" | "map" | "report" | "standard"),
        "translator" => matches!(ty, "book" | "bookSection" | "conferencePaper" | "journalArticle" | "dictionaryEntry" | "encyclopediaArticle" | "document" | "interview" | "webpage" | "newspaperArticle" | "magazineArticle" | "blogPost" | "preprint" | "manuscript" | "report"),
        "bookAuthor" => ty == "bookSection",
        "seriesEditor" => matches!(ty, "book" | "bookSection" | "conferencePaper" | "dictionaryEntry" | "encyclopediaArticle" | "map" | "report"),
        "reviewedAuthor" => matches!(ty, "journalArticle" | "magazineArticle" | "newspaperArticle"),
        "interviewer" | "interviewee" => ty == "interview",
        "director" | "producer" | "scriptwriter" => matches!(ty, "film" | "videoRecording" | "radioBroadcast" | "tvBroadcast"),
        "inventor" | "attorneyAgent" => ty == "patent",
        "programmer" => ty == "computerProgram",
        "presenter" => ty == "presentation",
        "artist" => ty == "artwork",
        "cartographer" => ty == "map",
        "recipient" => matches!(ty, "letter" | "email"),
        "performer" | "composer" | "wordsBy" => ty == "audioRecording",
        _ => false,
    }
}

/// 一条最多几位作者：大型物理合作组的论文有一万五千位，这里只挡失控的输入
pub const MAX_CREATORS: usize = 20_000;

/// 超了整条不写、说明白，不截断（查到的、补全的也一样）
pub fn creator_count(n: usize) -> Result<(), String> {
    if n > MAX_CREATORS { return Err(format!("作者（creators）最多 {MAX_CREATORS} 人，这里有 {n} 人。")); }
    Ok(())
}

pub fn validate_creators(group: &[CreatorInput], ty: &str) -> Result<(), String> {
    creator_count(group.len())?;
    for (i, p) in group.iter().enumerate() {
        let n = i + 1;
        if p.family.is_none() && p.given.is_none() && p.literal.is_none() {
            return Err(format!("creators 第 {n} 人没有姓名。"));
        }
        if p.literal.is_some() && (p.family.is_some() || p.given.is_some()) {
            return Err(format!("creators 第 {n} 人的 name 不能和 family、given 同写。"));
        }
        if !valid_role(&p.role, ty) { return Err(format!("creators 第 {n} 人的 role「{}」不适用于 {ty}。", p.role)); }
    }
    Ok(())
}

pub fn names(group: &[CreatorInput]) -> Option<String> {
    let parts: Vec<_> = group.iter().filter_map(|p| {
        let name = crate::import::complete::names(std::slice::from_ref(p))?;
        Some(if p.role == "author" { name } else { format!("{name}（{}）", p.role) })
    }).collect();
    (!parts.is_empty()).then(|| parts.join("; "))
}

/// 给模型看的名单这么多位以内全列，再多只列前三位和总数
pub const WHOLE: usize = 10;
pub const FIRST: usize = 3;

pub fn long(group: &[CreatorInput]) -> bool {
    group.len() > WHOLE
}

/// 名单里列给模型看的那几位
pub fn shown(group: &[CreatorInput]) -> &[CreatorInput] {
    if long(group) { &group[..FIRST] } else { group }
}

/// 给模型看的作者（改库卡上的用 [`names`]，照旧完整）
pub fn brief(group: &[CreatorInput]) -> Option<String> {
    let first = names(shown(group))?;
    Some(if long(group) { format!("{first} 等 {} 人", group.len()) } else { first })
}

/// 同上，手里只有 [`names`] 写好的一行
pub fn brief_line(line: &str) -> String {
    let all: Vec<&str> = line.split("; ").collect();
    if all.len() > WHOLE { format!("{} 等 {} 人", all[..FIRST].join("; "), all.len()) } else { line.into() }
}

/// 两份名单差在哪：去掉头尾一样的，中间那一截现在是谁、要换成谁
pub fn difference(now: &[CreatorInput], want: &[CreatorInput]) -> String {
    let head = now.iter().zip(want).take_while(|(a, b)| a == b).count();
    let tail = now[head..].iter().rev().zip(want[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (old, new) = (&now[head..now.len() - tail], &want[head..want.len() - tail]);
    let at = if old.len() > 1 { format!("第 {}–{} 位", head + 1, head + old.len()) } else { format!("第 {} 位", head + 1) };
    let who = |group: &[CreatorInput]| brief(group).unwrap_or_default();
    match (old.is_empty(), new.is_empty()) {
        (true, true) => "一样".into(),
        (true, false) if head == 0 => format!("最前面加 {} 人：{}", new.len(), who(new)),
        (true, false) => format!("第 {head} 位后面加 {} 人：{}", new.len(), who(new)),
        (false, true) => format!("{at}去掉：{}", who(old)),
        _ => {
            let (a, b) = (who(old), who(new));
            let split = if a == b { "（改分栏）" } else { "" };
            format!("{at}：{a} → {b}{split}")
        }
    }
}

/// 学术数据集该有的几样，缺了只提醒：持久编号、版本或日期、作者或机构
pub(super) fn dataset_gaps(f: &Found, g: &Got) -> Vec<String> {
    if g.item_type != "dataset" { return Vec::new(); }
    let has = |k: &str| g.fields.get(k).is_some_and(|v| !v.trim().is_empty());
    let lasting = f.doi.is_some() || has("DOI") || has("archiveID")
        || g.fields.get("url").is_some_and(|u| ["doi.org/", "hdl.handle.net/", "/ark:"].iter().any(|k| u.contains(k)));
    let missing: Vec<&str> = [(lasting, "DOI 这类持久编号"), (has("versionNumber") || has("date"), "版本或日期"), (!g.creators.is_empty(), "作者或机构")]
        .into_iter().filter(|(ok, _)| !ok).map(|(_, what)| what).collect();
    if missing.is_empty() { return Vec::new(); }
    vec![format!("数据集缺{}，引用前请补上；只是拿来用的数据放 Sources/。", missing.join("、"))]
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Original {
    pub file: String,
    pub sha: String,
    pub cloud: bool,
}

pub fn expand(r: &Value) -> Vec<Result<Option<formats::Record>, String>> {
    let parsed = match (r.get("bibtex"), r.get("ris")) {
        (None, None) => return vec![Ok(None)],
        (Some(_), Some(_)) => Err("bibtex、ris 每项只能写一种。".into()),
        (Some(v), None) => formats::parse(Format::Bibtex, v.as_str().unwrap_or_default()),
        (None, Some(v)) => formats::parse(Format::Ris, v.as_str().unwrap_or_default()),
    };
    match parsed {
        Ok(mut p) => {
            let Some(first) = p.records.first_mut() else {
                return vec![Err(format!("没有可解析的 BibTeX / RIS 题录。{}", p.warnings.join("；")))];
            };
            first.warnings.extend(p.warnings);
            p.records.into_iter().map(|x| Ok(Some(x))).collect()
        }
        Err(e) => vec![Err(e)],
    }
}

const TYPES: &[&str] = &[
    "book", "bookSection", "journalArticle", "conferencePaper", "thesis", "report", "preprint",
    "webpage", "newspaperArticle", "magazineArticle", "document", "dataset", "manuscript", "patent", "standard", "encyclopediaArticle",
    "dictionaryEntry", "blogPost", "presentation", "statute", "case", "interview", "film", "computerProgram", "map", "letter",
    "audioRecording", "artwork", "bill", "email", "forumPost", "hearing", "instantMessage", "podcast", "radioBroadcast", "tvBroadcast", "videoRecording",
];

pub(super) fn section(ty: &str) -> bool {
    matches!(ty, "bookSection" | "conferencePaper" | "dictionaryEntry" | "encyclopediaArticle")
}

impl New {
    pub fn record(&mut self, studio: &crate::Studio, cloud: bool, r: &Value, parsed: Option<formats::Record>) -> Result<(), String> {
        let mut g = parsed.as_ref().map(super::super::got_of_record).unwrap_or_default();
        if let Some(row) = parsed {
            self.found.tags = row.tags;
            self.warnings = row.warnings;
        }
        if self.input.is_empty() {
            self.input = r["fields"]["title"].as_str().map(String::from).or_else(|| g.fields.get("title").cloned()).unwrap_or_default();
        }
        if let Some(v) = r.get("type") { g.item_type = v.as_str().unwrap_or_default().trim().into(); }
        if let Some(fields) = r.get("fields") {
            for (k, v) in fields.as_object().ok_or("fields 要写字段名和值。")? {
                // 和换类型一样保留其他类型的合法字段。只补联网题录表不涉及的栏。
                if !TYPES.iter().any(|ty| crate::metadata::allowed(ty, k)) && !matches!(k.as_str(),
                    "container" | "url" | "extra" | "accessDate" | "shortTitle" | "libraryCatalog" | "archive" | "archiveLocation" | "callNumber" | "rights" | "citationKey" |
                    "repository" | "archiveID" | "websiteType" | "versionNumber" | "medium" | "numberOfVolumes" | "court" | "docketNumber" | "programmingLanguage" |
                    "patentNumber" | "country" | "assignee" | "genre" | "manuscriptType" | "standardNumber" | "status" | "section" | "meetingName" | "company") {
                    return Err(format!("不认得 fields.{k}。"));
                }
                let field = if k == "container" {
                    crate::fields::container_field(&g.item_type, &g.fields).ok_or("这种类型没有期刊或书名。")?
                } else { k };
                g.fields.insert(field.to_string(), v.as_str().ok_or_else(|| format!("fields.{k} 要写文字。"))?.trim().into());
            }
        }
        for k in ["title", "date"] {
            if let Some(v) = r.get(k) { g.fields.insert(k.into(), v.as_str().ok_or_else(|| format!("{k} 要写文字。"))?.trim().into()); }
        }
        self.input = g.fields.get("title").cloned().unwrap_or_default();
        if self.input.trim().is_empty() { return Err("缺少题名 title。".into()); }
        if !TYPES.contains(&g.item_type.as_str()) {
            return Err(format!("缺少或不认得 type「{}」。", g.item_type));
        }
        let source = r["source"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or("source 要写核实依据。")?;
        if let Some(v) = r.get("creators") {
            g.creators = creators(v, &g.item_type)?;
        } else if r.get("bibtex").is_none() && r.get("ris").is_none() {
            return Err("缺少 creators，无署名写 []。".into());
        } else {
            for person in &mut g.creators {
                if !valid_role(&person.role, &g.item_type) {
                    self.warnings.push(format!("{} 不适用于 {}，已按 contributor 导入。", person.role, g.item_type));
                    person.role = "contributor".into();
                }
            }
            validate_creators(&g.creators, &g.item_type)?;
        }
        self.urls = g.fields.get("url").cloned().into_iter().collect();
        self.found.doi = crate::fields::derive_columns(&g.fields).doi.or_else(|| {
            let url = g.fields.get("url")?;
            let u = engine_web::check_url(url).ok()?;
            matches!(u.host_str()?, "doi.org" | "dx.doi.org" | "www.doi.org").then(|| ids_of_url(url).0)?
        });
        if let Some(isbn) = g.fields.get("ISBN").filter(|s| !s.trim().is_empty()) {
            let checked = text::normalize_isbn(isbn).and_then(|i| crate::metadata::isbn_checked(&i))
                .ok_or("ISBN 格式或校验位有误。")?;
            // 章节保留所属图书的书号，但不能拿它认篇。
            if !section(&g.item_type) {
                self.found.isbn = Some(checked);
            }
        }
        self.found.arxiv = ["archiveID", "url", "extra"].iter().find_map(|k| super::super::arxiv_of(k, g.fields.get(*k)?));
        let extra = g.fields.entry("extra".into()).or_default();
        if !extra.is_empty() { extra.push('\n'); }
        extra.push_str(&format!("核实：{source}"));
        self.warnings.extend(dataset_gaps(&self.found, &g));
        self.found.record = Some(g);
        if let Some(v) = r.get("file") {
            let file = v.as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or("file 要写原件路径。")?;
            let path = crate::pith_tools::library::original(studio, file, cloud)?;
            let (sha, _) = zotero_import::util::hash_file(&path).map_err(|e| format!("读不了原件：{e}"))?;
            self.original = Some(Original { file: file.into(), sha, cloud });
        }
        Ok(())
    }
}

pub fn check_record(c: &Connection, new: &New, batch: &[New]) -> Result<Option<Line>, String> {
    let l = new.line(None);
    let Some(key) = &l.key else { return Ok(None) };
    if let Some(hit) = held(c, &l)? { return Ok(Some(hit)); }
    for prev in batch {
        let Some(other) = prev.line(None).key else { continue };
        if let Some(doi) = &key.record_doi
            && let Some(previous) = prev.found.doi.as_ref().or_else(|| prev.found.lookup.as_ref()?.fields.get("DOI"))
            && !doi.eq_ignore_ascii_case(previous) { continue; }
        let status = if key.same(&other) { EXISTS } else if key.alike(&other) { DUPLICATE } else { continue };
        return Ok(Some(Line { status: status.into(), same_as: Some(prev.n), ..l }));
    }
    Ok(None)
}

pub fn preview(plan: &Plan) -> (String, Vec<Line>) {
    let mut lines = outcome(plan, Vec::new());
    let mut text = String::from("预览（未写入）：");
    for l in &mut lines {
        if l.status == UNCHECKED && l.same_as.is_none() {
            l.status = "preview".into();
            l.note = format!("可添加。{}", l.warnings.join("；"));
        }
        if let Some(n) = l.same_as {
            if l.status == UNCHECKED { l.status = EXISTS.into(); }
            l.note = format!("与本批第 {} 条重复。{}", n + 1, l.warnings.join("；"));
        }
        let detail = l.preview.as_ref().map(Value::to_string).unwrap_or_default();
        text.push_str(&format!("\n- {} {detail} {}：{}", l.input, l.status, l.note));
    }
    (text, lines)
}
