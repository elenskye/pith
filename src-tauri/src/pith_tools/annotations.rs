//! `pith_annotations`：站主在阅读器里划的线、写的评论，按文献、按页交给模型。只读。
//! PDF 文件里自带的标注不归这里（引擎的 `pdf_annotations`）；Zotero 导入时已经收进库的外部标注照给，标明「PDF 自带」。

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

use super::{Ctx, Failure, Out};
use crate::common::err;
use crate::kb::cite::defang;
use crate::reader::{self, Annotation};
use crate::reader::find::fold;

/// 和 `src/reader/colors.ts` 同一套名字（测试里逐个对）
pub(super) const COLORS: [(&str, &str); 8] = [
    ("#ffd400", "黄"), ("#ff6666", "红"), ("#5fb236", "绿"), ("#2ea8e5", "蓝"),
    ("#a28ae5", "紫"), ("#e56eee", "品红"), ("#f19837", "橙"), ("#aaaaaa", "灰"),
];
pub(super) const KINDS: [(&str, &str); 8] = [
    ("highlight", "高亮"), ("underline", "下划线"), ("strikeout", "删除线"), ("note", "便签"),
    ("image", "区域"), ("ink", "手绘"), ("text", "文本框"), ("shape", "形状"),
];
/// 一次交回约多少字；单条比 `PIECE` 长的切开，保证续读总能往前走
const PAGE: usize = 12_000;
const PIECE: usize = 6_000;

/// 一段能单独交回的：它在哪份文献、哪一页下面，和正文
struct Unit {
    /// 文献、文件、页的标题，从大到小；和上一段一样的不重写
    heads: Vec<String>,
    body: String,
    row: usize,
    part: usize,
}

#[derive(Hash)]
struct Filter<'a> {
    colors: Vec<&'a str>,
    kinds: Vec<&'a str>,
    tags: Vec<String>,
    q: &'a str,
}

/// 一份附件：编号、名字、是不是 PDF、文件在不在
#[derive(Hash)]
struct File {
    id: i64,
    name: String,
    pdf: bool,
    here: bool,
}

pub(super) fn strings(v: &Value) -> Vec<&str> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

fn color_name(value: &str) -> String {
    let value = value.to_ascii_lowercase();
    COLORS.iter().find(|(hex, _)| *hex == value).map_or(value.clone(), |(_, name)| name.to_string())
}

/// 正文、评论写进一条列表里：空行去掉，折行缩进
fn inline(text: &str) -> String {
    defang(text).lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n  ")
}

fn has(text: &str, q: &str) -> bool {
    let folded = fold(q);
    if folded.is_empty() { text.contains(q) } else { fold(text).contains(&folded) }
}

impl Filter<'_> {
    fn tagged(&self, tags: &[String]) -> bool {
        self.tags.is_empty() || tags.iter().any(|t| self.tags.contains(&t.to_lowercase()))
    }

    fn takes(&self, a: &Annotation) -> bool {
        (self.colors.is_empty() || a.color.as_deref().is_some_and(|c| self.colors.contains(&color_name(c).as_str())))
            && (self.kinds.is_empty() || self.kinds.contains(&a.kind.as_str()))
            && self.tagged(&a.tags)
            && (self.q.is_empty() || [&a.text, &a.comment].into_iter().flatten().any(|t| has(t, self.q)))
    }

    fn any(&self) -> bool {
        !(self.colors.is_empty() && self.kinds.is_empty() && self.tags.is_empty() && self.q.is_empty())
    }
}

/// 在哪一页：物理页码在前，印刷页标签不一样的另写；跨到下一页的写两页
fn page_head(a: &Annotation, pdf: bool) -> Option<String> {
    let label = a.page_label.as_deref().map(str::trim).filter(|l| !l.is_empty());
    if !pdf {
        return label.map(|l| format!("### {}", defang(l)));
    }
    let page = a.page_index + 1;
    let position: Value = serde_json::from_str(a.position.as_str()?).unwrap_or_default();
    let across = position["nextPageRects"].as_array().is_some_and(|r| !r.is_empty());
    let mut out = if across { format!("### 第 {page}–{} 页", page + 1) } else { format!("### 第 {page} 页") };
    if let Some(label) = label.filter(|l| *l != page.to_string()) {
        out.push_str(&format!("（页标签 {}）", defang(label)));
    }
    Some(out)
}

fn tags_text(tags: &[String]) -> String {
    tags.iter().map(|t| format!(" #{}", defang(t))).collect()
}

#[cfg(test)]
thread_local! { pub(super) static FORMATTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

fn annotation(a: &Annotation, file: &File) -> String {
    #[cfg(test)]
    FORMATTED.set(FORMATTED.get() + 1);
    let kind = KINDS.iter().find(|(k, _)| *k == a.kind).map_or(a.kind.as_str(), |(_, name)| name);
    let mut head = format!("- {kind}");
    let mut marks: Vec<String> = a.color.as_deref().map(color_name).into_iter().collect();
    if a.is_external {
        marks.push("PDF 自带".into());
    }
    if let Some(author) = a.author_name.as_deref().filter(|n| !n.trim().is_empty()) {
        marks.push(defang(author));
    }
    if !marks.is_empty() {
        head.push_str(&format!("（{}）", marks.join("，")));
    }
    head.push_str(&tags_text(&a.tags));
    let full = |t: &Option<String>| t.as_deref().map(inline).filter(|t| !t.is_empty());
    let (text, comment) = (full(&a.text), full(&a.comment));
    match (text, comment) {
        (Some(text), Some(comment)) => format!("{head}：{text}\n  评论：{comment}"),
        (Some(text), None) => format!("{head}：{text}"),
        // 便签、文本框的字就在评论里
        (None, Some(comment)) if matches!(a.kind.as_str(), "note" | "text") => format!("{head}：{comment}"),
        (None, comment) => {
            let look = if file.pdf && file.here && crate::engines::has("pdf_render") {
                format!("，用 pdf_render 看 {} 第 {} 页", crate::pdf::tools::file_id(file.id), a.page_index + 1)
            } else {
                String::new()
            };
            format!("{head}：没有文字{look}{}", comment.map(|c| format!("\n  评论：{c}")).unwrap_or_default())
        }
    }
}

/// 太长的切开，优先断在换行处
fn pieces(body: String, heads: Vec<String>, row: usize, skip: usize, remaining: &mut usize, units: &mut Vec<Unit>) {
    let mut from = 0;
    let mut part = 0;
    while from < body.len() || part == 0 {
        let rest = &body[from..];
        let mut end = rest.char_indices().nth(PIECE).map_or(rest.len(), |(i, _)| i);
        if end < rest.len()
            && let Some(at) = rest[..end].char_indices().skip(PIECE / 2).filter(|(_, c)| *c == '\n').last()
        {
            end = at.0 + 1;
        }
        part += 1;
        if part > skip {
            let mut text = if from == 0 { String::new() } else { "（接上）".to_string() };
            text.push_str(&rest[..end]);
            *remaining = remaining.saturating_sub(text.chars().count() + 1);
            let next = if end == rest.len() { 0 } else { part };
            units.push(Unit { heads: heads.clone(), body: text, row, part: next });
            if *remaining == 0 { break }
        }
        from += end;
    }
}

fn files(c: &Connection, cond: &str, id: i64) -> Result<Vec<File>, String> {
    let sql = format!(
        "SELECT a.id, COALESCE(a.title, a.original_name, ''), IFNULL(f.ext, '') = 'pdf' OR IFNULL(a.content_type, '') = 'application/pdf', a.status = 'ok' AND a.sha256 IS NOT NULL
           FROM attachments a LEFT JOIN files f ON f.sha256 = a.sha256 WHERE a.deleted_at IS NULL AND {cond} ORDER BY a.id"
    );
    let mut st = c.prepare_cached(&sql).map_err(err)?;
    st.query_map([id], |r| Ok(File { id: r.get(0)?, name: r.get(1)?, pdf: r.get(2)?, here: r.get(3)? }))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
}

/// 条目的标题行；不在库里、在回收站里的是 None
fn item_head(c: &Connection, id: i64) -> Result<Option<String>, String> {
    c.prepare_cached(&format!(
        "SELECT '# [条目 ' || i.id || '] ' || COALESCE(i.title, '（没有题名）')
             || COALESCE(' · ' || NULLIF((SELECT group_concat(name, '；') FROM
                    (SELECT {} AS name FROM creators cr WHERE cr.item_id=i.id ORDER BY cr.position LIMIT 3)), ''), '')
             || COALESCE(' · ' || i.year, '')
         FROM items i WHERE i.id=?1 AND i.deleted_at IS NULL", crate::library::CREATOR_NAME
    )).map_err(err)?.query_row([id], |r| r.get(0)).optional().map_err(err)
}

struct Document {
    head: String,
    files: Vec<(File, Vec<Annotation>)>,
    single_pdf: bool,
    count: i64,
    notes: Vec<Note>,
}

#[derive(Hash)]
struct Note {
    title: Option<String>,
    html: String,
    tags: Vec<String>,
}

fn notes(c: &Connection, item: i64) -> Result<Vec<Note>, String> {
    let mut st = c.prepare_cached(
        "SELECT n.id, n.title, n.html, t.name FROM notes n
         LEFT JOIN note_tags x ON x.note_id=n.id LEFT JOIN tags t ON t.id=x.tag_id
         WHERE n.item_id=?1 AND n.deleted_at IS NULL ORDER BY n.id, t.name"
    ).map_err(err)?;
    let mut rows = st.query([item]).map_err(err)?;
    let mut list = Vec::new();
    let mut last = None;
    while let Some(r) = rows.next().map_err(err)? {
        let id: i64 = r.get(0).map_err(err)?;
        if last != Some(id) {
            list.push(Note { title: r.get(1).map_err(err)?, html: r.get(2).map_err(err)?, tags: Vec::new() });
            last = Some(id);
        }
        if let Some(tag) = r.get(3).map_err(err)? {
            list.last_mut().unwrap().tags.push(tag);
        }
    }
    Ok(list)
}

pub(super) fn list(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let ids: Vec<i64> = args["ids"].as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
    let pdfs = strings(&args["pdfs"]);
    if ids.is_empty() && pdfs.is_empty() {
        return Err(Failure::Invalid("请给 ids（条目号）或 pdfs（如 PDF-12）".into()));
    }
    let pdfs = pdfs
        .into_iter()
        .map(|raw| {
            raw.trim().strip_prefix("PDF-").and_then(|n| n.parse::<i64>().ok()).filter(|n| *n > 0).ok_or_else(|| Failure::Invalid(format!("「{raw}」不是 PDF 编号，写成 PDF-12 这样")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let filter = Filter {
        colors: strings(&args["colors"]),
        kinds: strings(&args["kinds"]),
        tags: strings(&args["tags"]).into_iter().map(|t| t.trim().trim_start_matches('#').to_lowercase()).filter(|t| !t.is_empty()).collect(),
        q: args["q"].as_str().unwrap_or_default().trim(),
    };
    let with_notes = args["notes"].as_bool().unwrap_or(false);
    let from = match args["offset"].as_str().unwrap_or_default().trim() {
        "" => None,
        s => Some(s.split_once('-').and_then(|(n, seen)| Some((n.parse::<usize>().ok()?, seen))).ok_or_else(|| Failure::Invalid("offset 照抄上次交回的 next_offset".into()))?),
    };

    ctx.go_on()?;
    let (mut docs, missing) = ctx.state.with_db(|c| {
        // 几份文献出自同一刻
        let c = &*crate::common::Tx::begin(c)?;
        let mut docs = Vec::new();
        let mut missing = Vec::new();
        let (mut seen, mut read) = (HashSet::new(), HashSet::new());
        for id in ids.into_iter().filter(|id| seen.insert(*id)) {
            if ctx.go_on().is_err() { break }
            let Some(head) = item_head(c, id)? else {
                missing.push((false, id));
                continue;
            };
            let files = files(c, "a.item_id = ?1", id)?;
            read.extend(files.iter().map(|f| f.id));
            let mut rows = Vec::new();
            for file in files {
                if ctx.go_on().is_err() { break }
                let list = reader::annotation_rows(c, file.id, None, None)?;
                rows.push((file, list));
            }
            if ctx.go_on().is_err() { break }
            let (count, notes) = if with_notes {
                (0, notes(c, id)?)
            } else {
                let count = c.query_row("SELECT count(*) FROM notes WHERE item_id = ?1 AND deleted_at IS NULL", [id], |r| r.get(0)).map_err(err)?;
                (count, Vec::new())
            };
            docs.push(Document { head, files: rows, single_pdf: false, count, notes });
        }
        for id in pdfs.into_iter().filter(|id| !read.contains(id)).collect::<Vec<_>>() {
            if ctx.go_on().is_err() { break }
            if !read.insert(id) {
                continue;
            }
            let item: Option<Option<i64>> = c
                .prepare_cached("SELECT item_id FROM attachments WHERE id = ?1 AND deleted_at IS NULL")
                .map_err(err)?
                .query_row([id], |r| r.get(0))
                .optional()
                .map_err(err)?;
            let head = match item {
                None => None,
                Some(None) => Some("# 独立的 PDF".to_string()),
                Some(Some(item)) => item_head(c, item)?,
            };
            let mut files = files(c, "a.id = ?1", id)?;
            let (Some(head), Some(_)) = (head, files.first().filter(|f| f.pdf)) else {
                missing.push((true, id));
                continue;
            };
            let list = reader::annotation_rows(c, id, None, None)?;
            docs.push(Document { head, files: vec![(files.remove(0), list)], single_pdf: true, count: 0, notes: Vec::new() });
        }
        Ok((docs, missing))
    })?;
    ctx.go_on()?;
    let missing: Vec<_> = missing.into_iter().map(|(pdf, id)| {
        if pdf { crate::pdf::tools::file_id(id) } else { format!("条目 {id}") }
    }).collect();
    // 每条记原始字段的前缀指纹。游标落在长条中间时，只重切那一条。
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    (&filter, with_notes).hash(&mut hash);
    let mut marks = Vec::new();
    let mut total = 0;
    for doc in &mut docs {
        ctx.go_on()?;
        doc.head.hash(&mut hash);
        let before = total;
        for (file, list) in &mut doc.files {
            list.retain(|a| filter.takes(a));
            if doc.single_pdf { file.hash(&mut hash); }
            for a in list {
                (&*file, a).hash(&mut hash);
                marks.push(hash.finish());
                total += 1;
            }
        }
        if before == total {
            (doc.single_pdf, "empty").hash(&mut hash);
            marks.push(hash.finish());
        }
        if doc.count > 0 {
            doc.count.hash(&mut hash);
            marks.push(hash.finish());
        }
        doc.notes.retain_mut(|note| {
            if !filter.tagged(&note.tags) { return false }
            if !filter.q.is_empty() {
                note.html = crate::text::html_to_text(&note.html);
                if !has(&note.html, filter.q) && !has(note.title.as_deref().unwrap_or_default(), filter.q) {
                    return false;
                }
            }
            note.hash(&mut hash);
            marks.push(hash.finish());
            total += 1;
            true
        });
    }
    let resume = from.and_then(|(n, seen)| {
        let (stamp, part) = seen.split_once(':')?;
        let part = part.parse::<usize>().ok()?;
        let index = n.checked_sub(1)?;
        (marks.get(index)?.to_string() == stamp && (part > 0 || n < marks.len())).then_some((n, part))
    });
    let changed = from.is_some() && resume.is_none();
    let (skip, part) = resume.unwrap_or_default();
    let mut units = Vec::new();
    let mut row = 0;
    let mut remaining = PAGE;
    let nothing = if filter.any() { "没有合条件的标注。" } else { "没有标注。" };
    for Document { head, files, single_pdf, count, notes } in docs {
        ctx.go_on()?;
        let before = row;
        let mut empty_heads = vec![head.clone()];
        for (file, list) in files {
            ctx.go_on()?;
            if !list.is_empty() && (row + list.len() < skip || (row + list.len() == skip && part == 0)) {
                row += list.len();
                continue;
            }
            let name = if file.pdf { format!("{} {}", crate::pdf::tools::file_id(file.id), file.name) } else { file.name.clone() };
            let gone = if file.here { "" } else { "（文件不在了，标注还在）" };
            let file_head = format!("## {}{gone}", name.trim());
            if single_pdf { empty_heads.push(format!("## {}", name.trim())); }
            for a in list {
                row += 1;
                if row < skip || (row == skip && part == 0) { continue }
                ctx.go_on()?;
                let mut heads = vec![head.clone(), file_head.clone()];
                heads.extend(page_head(&a, file.pdf));
                pieces(annotation(&a, &file), heads, row, if row == skip { part } else { 0 }, &mut remaining, &mut units);
                if remaining == 0 { break }
            }
            if remaining == 0 { break }
        }
        if remaining == 0 { break }
        if before == row {
            row += 1;
            if row > skip {
                units.push(Unit { heads: empty_heads, body: nothing.into(), row, part: 0 });
            }
        }
        if count > 0 {
            row += 1;
            if row > skip {
                units.push(Unit { heads: vec![head.clone(), "## 条目笔记".into()], body: format!("有 {count} 条，加 notes=true 一起给。"), row, part: 0 });
            }
        }
        for note in notes {
            row += 1;
            if row < skip || (row == skip && part == 0) { continue }
            ctx.go_on()?;
            let text = if filter.q.is_empty() { crate::text::html_to_text(&note.html) } else { note.html };
            let title = note.title.unwrap_or_default();
            let title = if title.trim().is_empty() { String::new() } else { format!("：{}", defang(title.trim())) };
            let heads = vec![head.clone(), format!("## 条目笔记{title}{}", tags_text(&note.tags))];
            pieces(defang(text.trim()), heads, row, if row == skip { part } else { 0 }, &mut remaining, &mut units);
            if remaining == 0 { break }
        }
        if remaining == 0 { break }
    }
    if units.is_empty() && from.is_none() {
        return Err(Failure::Missing);
    }
    let mut text = String::from("（站主在 Pith 阅读器里的标注。页码是 PDF 的物理页；引用键用 pith_citation 按条目号取。）\n");
    if changed {
        text.push_str("（标注或读取范围有变化，这次从头给，以这次为准。）\n");
    }
    if !missing.is_empty() {
        text.push_str(&format!("（找不到：{}）\n", missing.join("、")));
    }
    let mut at: &[String] = &[];
    let mut next = 0;
    for unit in &units {
        let same = at.iter().zip(&unit.heads).take_while(|(a, b)| a == b).count();
        let mut add: String = unit.heads[same..].iter().map(|h| format!("\n{h}\n")).collect();
        add.push_str(&unit.body);
        add.push('\n');
        let more = format!("{text}{add}");
        if next > 0 && (more.chars().count() > PAGE || !crate::harness::clear::fits(&more)) {
            break;
        }
        text = more;
        at = &unit.heads;
        next += 1;
    }
    let mut data = json!({ "total": total, "missing": missing });
    if changed {
        data["restarted"] = true.into();
    }
    if let Some(last) = units.get(..next).and_then(|page| page.last())
        && (last.row < marks.len() || last.part > 0)
    {
        let next = format!("{}-{}:{}", last.row, marks[last.row - 1], last.part);
        text.push_str(&format!("\n（没完，接着读用 offset={next}。）"));
        data["next_offset"] = next.into();
    }
    Ok(Out { text, data })
}
