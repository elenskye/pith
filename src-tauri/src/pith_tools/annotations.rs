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
}

struct Filter<'a> {
    colors: Vec<&'a str>,
    kinds: Vec<&'a str>,
    tags: Vec<String>,
    q: &'a str,
}

/// 一份附件：编号、名字、是不是 PDF、文件在不在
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
    let across = a.position["nextPageRects"].as_array().is_some_and(|r| !r.is_empty());
    let mut out = if across { format!("### 第 {page}–{} 页", page + 1) } else { format!("### 第 {page} 页") };
    if let Some(label) = label.filter(|l| *l != page.to_string()) {
        out.push_str(&format!("（页标签 {}）", defang(label)));
    }
    Some(out)
}

fn tags_text(tags: &[String]) -> String {
    tags.iter().map(|t| format!(" #{}", defang(t))).collect()
}

fn annotation(a: &Annotation, file: &File) -> String {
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
fn pieces(body: String) -> Vec<String> {
    let chars: Vec<char> = body.chars().collect();
    if chars.len() <= PIECE {
        return vec![body];
    }
    let mut out = Vec::new();
    let mut from = 0;
    while from < chars.len() {
        let mut to = (from + PIECE).min(chars.len());
        if to < chars.len() && let Some(at) = chars[from + PIECE / 2..to].iter().rposition(|c| *c == '\n') {
            to = from + PIECE / 2 + at + 1;
        }
        let part: String = chars[from..to].iter().collect();
        out.push(if from == 0 { part } else { format!("（接上）{part}") });
        from = to;
    }
    out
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
    if !c.prepare_cached("SELECT 1 FROM items WHERE id = ?1 AND deleted_at IS NULL").map_err(err)?.exists([id]).map_err(err)? {
        return Ok(None);
    }
    let d = crate::library::item_get(c, id)?;
    let by = d.creators.iter().map(|c| c.name.as_str()).take(3).collect::<Vec<_>>().join("；");
    let mut out = format!("# [条目 {id}] {}", d.title.as_deref().unwrap_or("（没有题名）"));
    for part in [by, d.year.map(|y| y.to_string()).unwrap_or_default()] {
        if !part.is_empty() {
            out.push_str(&format!(" · {part}"));
        }
    }
    Ok(Some(out))
}

/// 一份文献下面的：几份附件里合条件的标注。交回放进去几条
fn collect(c: &Connection, head: &str, files: &[File], filter: &Filter<'_>, units: &mut Vec<Unit>) -> Result<usize, String> {
    let mut count = 0;
    for file in files {
        let list = reader::annotations_list(c, file.id)?;
        if list.is_empty() {
            continue;
        }
        let name = if file.pdf { format!("{} {}", crate::pdf::tools::file_id(file.id), file.name) } else { file.name.clone() };
        let gone = if file.here { "" } else { "（文件不在了，标注还在）" };
        let file_head = format!("## {}{gone}", name.trim());
        for a in list.iter().filter(|a| filter.takes(a)) {
            count += 1;
            let mut heads = vec![head.to_string(), file_head.clone()];
            heads.extend(page_head(a, file.pdf));
            units.extend(pieces(annotation(a, file)).into_iter().map(|body| Unit { heads: heads.clone(), body }));
        }
    }
    Ok(count)
}

struct Note {
    title: Option<String>,
    html: String,
    tags: Vec<String>,
}

fn notes(c: &Connection, item: i64) -> Result<Vec<Note>, String> {
    let mut st = c.prepare_cached("SELECT id, title, html FROM notes WHERE item_id = ?1 AND deleted_at IS NULL ORDER BY id").map_err(err)?;
    let mut tags = c.prepare_cached("SELECT t.name FROM note_tags x JOIN tags t ON t.id = x.tag_id WHERE x.note_id = ?1 ORDER BY t.name").map_err(err)?;
    let rows: Vec<(i64, Option<String>, String)> =
        st.query_map([item], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    rows.into_iter()
        .map(|(id, title, html)| Ok(Note { title, html, tags: tags.query_map([id], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)? }))
        .collect()
}

/// 读过的这几段的指纹，跟着 `next_offset` 走
fn mark(units: &[Unit]) -> String {
    crate::notes::form::rev(&units.iter().map(|u| format!("{}\n{}\0", u.heads.join("\n"), u.body)).collect::<String>())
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

    let (units, total, missing) = ctx.state.with_db(|c| {
        // 几份文献出自同一刻
        let c = &*crate::common::Tx::begin(c)?;
        let mut units: Vec<Unit> = Vec::new();
        let (mut total, mut missing) = (0, Vec::new());
        let (mut seen, mut read) = (HashSet::new(), HashSet::new());
        let nothing = if filter.any() { "没有合条件的标注。" } else { "没有标注。" };
        for id in ids.into_iter().filter(|id| seen.insert(*id)) {
            let Some(head) = item_head(c, id)? else {
                missing.push(format!("条目 {id}"));
                continue;
            };
            let files = files(c, "a.item_id = ?1", id)?;
            read.extend(files.iter().map(|f| f.id));
            let notes = notes(c, id)?;
            let found = collect(c, &head, &files, &filter, &mut units)?;
            total += found;
            if found == 0 {
                units.push(Unit { heads: vec![head.clone()], body: nothing.into() });
            }
            if !with_notes {
                if !notes.is_empty() {
                    units.push(Unit { heads: vec![head, "## 条目笔记".into()], body: format!("有 {} 条，加 notes=true 一起给。", notes.len()) });
                }
                continue;
            }
            for note in notes {
                let text = crate::text::html_to_text(&note.html);
                let title = note.title.unwrap_or_default();
                if !filter.tagged(&note.tags) || !(filter.q.is_empty() || has(&text, filter.q) || has(&title, filter.q)) {
                    continue;
                }
                total += 1;
                let title = if title.trim().is_empty() { String::new() } else { format!("：{}", defang(title.trim())) };
                let heads = vec![head.clone(), format!("## 条目笔记{title}{}", tags_text(&note.tags))];
                units.extend(pieces(defang(text.trim())).into_iter().map(|body| Unit { heads: heads.clone(), body }));
            }
        }
        for id in pdfs.into_iter().filter(|id| !read.contains(id)).collect::<Vec<_>>() {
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
            let files = files(c, "a.id = ?1", id)?;
            let (Some(head), Some(file)) = (head, files.first().filter(|f| f.pdf)) else {
                missing.push(crate::pdf::tools::file_id(id));
                continue;
            };
            let found = collect(c, &head, &files, &filter, &mut units)?;
            total += found;
            if found == 0 {
                let name = format!("## {} {}", crate::pdf::tools::file_id(id), file.name);
                units.push(Unit { heads: vec![head, name.trim().into()], body: nothing.into() });
            }
        }
        Ok((units, total, missing))
    })?;
    if units.is_empty() && from.is_none() {
        return Err(Failure::Missing);
    }
    // 接着读的认前面那几段：两次之间站主改过标注（或者换了筛法），照段数接就会漏、会重，从头给
    let offset = from.filter(|(n, seen)| *n < units.len() && mark(&units[..*n]) == *seen).map_or(0, |(n, _)| n);
    let changed = from.is_some() && offset == 0;

    let mut text = String::from("（站主在 Pith 阅读器里的标注。页码是 PDF 的物理页；引用键用 pith_citation 按条目号取。）\n");
    if changed {
        text.push_str("（标注或读取范围有变化，这次从头给，以这次为准。）\n");
    }
    if !missing.is_empty() {
        text.push_str(&format!("（找不到：{}）\n", missing.join("、")));
    }
    let mut at: &[String] = &[];
    let mut next = offset;
    for unit in &units[offset..] {
        let same = at.iter().zip(&unit.heads).take_while(|(a, b)| a == b).count();
        let mut add: String = unit.heads[same..].iter().map(|h| format!("\n{h}\n")).collect();
        add.push_str(&unit.body);
        add.push('\n');
        let more = format!("{text}{add}");
        if next > offset && (more.chars().count() > PAGE || !crate::harness::clear::fits(&more)) {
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
    if next < units.len() {
        let next = format!("{next}-{}", mark(&units[..next]));
        text.push_str(&format!("\n（没完，接着读用 offset={next}。）"));
        data["next_offset"] = next.into();
    }
    Ok(Out { text, data })
}
