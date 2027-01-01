//! 盘点清单 `pith_library_list`：把文献库的条目、原文层的材料照编号从小到大一页页翻完。
//! 按编号续取（`after`），翻页期间有人增删也不重不漏；条目号、材料号都不会挪。

use rusqlite::{Connection, params};
use serde_json::{Map, Value, json};

use super::{Ctx, Failure, Out, access};
use crate::common::err;
use crate::kb::files;
use crate::text::short;

pub(super) const HINT: &str = "全部条目用 pith_library_list 翻，别按编号猜。";

/// 这一家拿不拿得到这件（拿不到的不往它上面指）
pub(super) fn open(ctx: &Ctx<'_>) -> Result<bool, String> {
    ctx.state.with_db(|c| Ok(access::enabled_tools(c, ctx.client.family)?.iter().any(|s| s.name == "pith_library_list")))
}

/// 材料的几类：网页分正文和搜索摘要（`web_pages.kind`），存在 Sources/ 里的网页原件算文件
const SOURCES: &str = "SELECT m.id, m.title, m.sub, m.tended_at AS at, m.source_kind, m.source_ref,
    CASE WHEN m.source_kind = 'web_page' THEN CASE WHEN w.kind = 'search' THEN 'search' ELSE 'web' END
         WHEN m.source_kind = 'concept_text' THEN 'book'
         WHEN m.source_kind IN ('attachment', 'attachment_gone') OR f.format = 'pdf' THEN 'pdf'
         WHEN m.kind = 'image' THEN 'image' ELSE 'file' END AS type,
    COALESCE(m.source_kind IN ('attachment', 'concept_text') AND (a.deleted_at IS NOT NULL OR n.deleted_at IS NOT NULL OR i.deleted_at IS NOT NULL), 0) AS trashed,
    w.id AS page, w.final_url AS url, w.fetched_at, f.id AS file, f.format, f.missing_at, a.id AS pdf, i.id AS item,
    m.source_kind IS 'attachment_gone' AS gone
  FROM kb_materials m
  LEFT JOIN web_pages w ON m.source_kind = 'web_page' AND w.id = CAST(m.source_ref AS INTEGER)
  LEFT JOIN kb_files f ON m.source_kind = 'file' AND f.id = CAST(m.source_ref AS INTEGER)
  LEFT JOIN attachments a ON m.source_kind = 'attachment' AND a.id = CAST(m.source_ref AS INTEGER)
  LEFT JOIN notes n ON n.id = a.note_id
  LEFT JOIN concept_texts t ON m.source_kind = 'concept_text' AND t.uid = m.source_ref
  LEFT JOIN items i ON i.id = COALESCE(m.item_id, a.item_id, t.item_id)";

const ITEMS: &str = "SELECT id, title, item_type AS type, year, doi, updated_at AS at, deleted_at IS NOT NULL AS trashed FROM items";

const SOURCE_TYPES: [(&str, &str); 6] =
    [("book", "书"), ("pdf", "PDF"), ("file", "文件"), ("image", "图片"), ("web", "网页正文"), ("search", "搜索摘要")];

/// 更新时间不早于给的那一刻（没给都算）。两边都交给 SQLite 换算，带时区、只写日期的都认
const SINCE: &str = "(?1 IS NULL OR julianday(at) >= julianday(?1))";

fn since(c: &Connection, args: &Value) -> Result<Option<String>, Failure> {
    let Some(raw) = args["updated_since"].as_str().map(str::trim).filter(|s| !s.is_empty()) else { return Ok(None) };
    // 光一个数字 SQLite 会当成儒略日
    let dated = raw.len() >= 10 && raw.as_bytes()[4] == b'-' && raw.as_bytes()[7] == b'-';
    let known: bool = c.query_row("SELECT julianday(?1) IS NOT NULL", [raw], |r| r.get(0)).map_err(err)?;
    if !dated || !known {
        return Err(Failure::Invalid("updated_since 写 ISO 时间，如 2026-12-01 或 2026-12-01T08:00:00Z".into()));
    }
    Ok(Some(raw.into()))
}

pub(super) fn list(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let source = args["kind"] == "source";
    let ty = args["type"].as_str().map(str::trim).filter(|s| !s.is_empty());
    if source && let Some(t) = ty && !SOURCE_TYPES.iter().any(|(k, _)| *k == t) {
        return Err(Failure::Invalid("kind=source 的 type 写 book、pdf、file、image、web 或 search".into()));
    }
    let (after, limit) = (args["after"].as_i64().unwrap(), args["limit"].as_i64().unwrap());
    ctx.state.with_db(|c| {
        // 总数和这一页出自同一刻
        let c = &*crate::common::Tx::begin(c)?;
        let since = match since(c, args) {
            Ok(s) => s,
            Err(e) => return Ok(Err(e)),
        };
        let from = if source { SOURCES } else { ITEMS };
        let as_of = crate::text::now_iso();
        let count = |trashed: bool| c.query_row(
            &format!("SELECT COUNT(*) FROM ({from}) WHERE trashed = ?3 AND {SINCE} AND (?2 IS NULL OR type = ?2)"),
            params![since, ty, trashed], |r| r.get::<_, i64>(0)).map_err(err);
        let (total, trashed) = (count(false)?, count(true)?);
        let mut by_type: Vec<(String, i64)> = c.prepare(&format!("SELECT type, COUNT(*) AS n FROM ({from}) WHERE NOT trashed AND {SINCE} GROUP BY type ORDER BY n DESC, type")).map_err(err)?
            .query_map([&since], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
        let mut rows = if source { sources(c, &since, ty, after, limit + 1)? } else { items(c, &since, ty, after, limit + 1)? };
        let more = rows.len() as i64 > limit;
        rows.truncate(limit as usize);
        let next = rows.last().filter(|_| more).and_then(|(v, _)| v["id"].as_i64());

        // 数据集单列：能进文献库，但不算论文
        let datasets = (!source).then(|| by_type.iter().position(|(t, _)| t == "dataset").map_or(0, |i| by_type.remove(i).1));
        let what = if source { "原文层" } else { "文献库" };
        let filtered = if since.is_some() || ty.is_some() { "符合条件的" } else { "" };
        let mut text = format!("{what}{filtered}共 {total} 条，这里 {} 条。", rows.len());
        if !by_type.is_empty() {
            let label = |t: &str| SOURCE_TYPES.iter().find(|(k, _)| source && *k == t).map_or_else(|| t.to_string(), |(k, name)| format!("{name} {k}"));
            text.push_str(&format!("按类型：{}。", by_type.iter().map(|(t, n)| format!("{} {n}", label(t))).collect::<Vec<_>>().join("，")));
        }
        if let Some(n) = datasets.filter(|n| *n > 0) { text.push_str(&format!("数据集 dataset {n}，另计，不算论文。")); }
        if trashed > 0 { text.push_str(&format!("另有 {trashed} 条在回收站，没列。")); }
        for (_, line) in &rows { text.push_str(&format!("\n{line}")); }
        text.push_str(&match next {
            Some(n) => format!("\n（没完，接着翻：after={n}，别的参数不变。）"),
            None => "\n（到底了。）".into(),
        });
        let mut data = json!({
            "kind": if source { "source" } else { "item" }, "total": total, "trashed": trashed, "as_of": as_of,
            "by_type": by_type.into_iter().map(|(t, n)| (t, n.into())).collect::<Map<String, Value>>(),
            "rows": rows.into_iter().map(|(v, _)| v).collect::<Vec<_>>(),
        });
        if let Some(n) = datasets { data["datasets"] = n.into(); }
        if let Some(n) = next { data["next"] = n.into(); }
        Ok(Ok(Out { text, data }))
    })?
}

/// 更新时间写给模型看：到秒
fn when(at: &str) -> String {
    at.get(..19).filter(|_| at.ends_with('Z')).map_or_else(|| at.to_string(), |s| format!("{s}Z"))
}

/// 去掉空着的栏
fn packed(mut v: Value) -> Value {
    if let Some(o) = v.as_object_mut() { o.retain(|_, x| !x.is_null()); }
    v
}

fn page(from: &str) -> String {
    format!("SELECT * FROM ({from}) WHERE id > ?3 AND NOT trashed AND {SINCE} AND (?2 IS NULL OR type = ?2) ORDER BY id LIMIT ?4")
}

fn items(c: &Connection, since: &Option<String>, ty: Option<&str>, after: i64, limit: i64) -> Result<Vec<(Value, String)>, String> {
    let sql = format!("SELECT x.*, (SELECT {} FROM creators cr WHERE cr.item_id = x.id ORDER BY cr.role <> 'author', cr.position LIMIT 1) AS first,
        (SELECT COUNT(*) FROM creators cr WHERE cr.item_id = x.id) AS people FROM ({}) x ORDER BY x.id", crate::library::CREATOR_NAME, page(ITEMS));
    let mut st = c.prepare(&sql).map_err(err)?;
    st.query_map(params![since, ty, after, limit], |r| {
        let id: i64 = r.get("id")?;
        let title = short(&r.get::<_, Option<String>>("title")?.unwrap_or_default(), 200);
        let (ty, year, doi): (String, Option<i64>, Option<String>) = (r.get("type")?, r.get("year")?, r.get("doi")?);
        let (first, people): (Option<String>, i64) = (r.get("first")?, r.get("people")?);
        let at = when(&r.get::<_, String>("at")?);
        let who = first.as_ref().map(|f| if people > 1 { format!("{f} 等 {people} 人") } else { f.clone() });
        let rest: Vec<String> = [who, year.map(|y| y.to_string()), Some(ty.clone()), doi.clone(), Some(format!("更新 {at}"))].into_iter().flatten().collect();
        let line = format!("[条目 {id}] 《{title}》 {}", rest.join(" · "));
        Ok((packed(json!({ "id": id, "title": title, "type": ty, "year": year, "creator": first, "creators": people, "doi": doi, "updated_at": at })), line))
    }).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

fn sources(c: &Connection, since: &Option<String>, ty: Option<&str>, after: i64, limit: i64) -> Result<Vec<(Value, String)>, String> {
    let sql = format!("SELECT x.*, (SELECT COUNT(*) FROM passages p WHERE p.material_id = x.id) AS passages,
        (SELECT MIN(b.id) FROM web_blocks b WHERE b.page_id = x.page) AS w_first, (SELECT MAX(b.id) FROM web_blocks b WHERE b.page_id = x.page) AS w_last
        FROM ({}) x ORDER BY x.id", page(SOURCES));
    let mut st = c.prepare(&sql).map_err(err)?;
    let mut rows = st.query(params![since, ty, after, limit]).map_err(err)?;
    let mut out = Vec::new();
    while let Some(r) = rows.next().map_err(err)? {
        out.push(source_row(c, r)?);
    }
    Ok(out)
}

fn source_row(c: &Connection, r: &rusqlite::Row<'_>) -> Result<(Value, String), String> {
    fn get<T: rusqlite::types::FromSql>(r: &rusqlite::Row<'_>, k: &str) -> Result<T, String> { r.get(k).map_err(err) }
    let (id, ty): (i64, String) = (get(r, "id")?, get(r, "type")?);
    let (title, sub) = (short(&get::<String>(r, "title")?, 200), short(&get::<String>(r, "sub")?, 120));
    let at = when(&get::<String>(r, "at")?);
    let web = matches!(ty.as_str(), "web" | "search");
    // 搜索快照的网址是程序自己的写法，打不开
    let url = get::<Option<String>>(r, "url")?.filter(|_| ty == "web");
    let fetched = get::<Option<String>>(r, "fetched_at")?.map(|t| when(&t));
    let span = match (get::<Option<i64>>(r, "w_first")?, get::<Option<i64>>(r, "w_last")?) {
        (Some(a), Some(b)) if a < b => Some(format!("W{a}–W{b}")),
        (Some(a), _) => Some(format!("W{a}")),
        _ => None,
    };
    let file = if let Some(a) = get::<Option<i64>>(r, "pdf")? {
        Some(crate::pdf::tools::file_id(a))
    } else if let (Some(f), true) = (get::<Option<i64>>(r, "file")?, get::<Option<String>>(r, "format")?.as_deref().and_then(files::Format::from_key).is_some_and(files::Format::engine)) {
        Some(files::file_id(f))
    } else if ty == "book" {
        files::tool_id(c, get::<Option<String>>(r, "source_kind")?.as_deref(), get::<Option<String>>(r, "source_ref")?.as_deref())?
    } else {
        None
    };
    let (passages, item): (i64, Option<i64>) = (get(r, "passages")?, get(r, "item")?);
    let missing = get::<Option<String>>(r, "missing_at")?.is_some() || get::<bool>(r, "gone")?;
    let name = SOURCE_TYPES.iter().find(|(k, _)| *k == ty).map_or("", |(_, n)| n);
    let mut rest: Vec<String> = [Some(sub.clone()).filter(|s| !s.is_empty()), url.clone(), span.clone(), fetched.as_ref().filter(|_| web).map(|t| format!("取回 {t}")),
        file.clone(), item.map(|i| format!("条目 {i}"))].into_iter().flatten().collect();
    if !web { rest.push(format!("{passages} 段")); }
    if missing { rest.push("原件不在了".into()); }
    rest.push(format!("更新 {at}"));
    let line = format!("[材料 {id}] {name} 《{title}》 {}", rest.join(" · "));
    let mut v = json!({ "id": id, "title": title, "type": ty, "note": Some(sub).filter(|s| !s.is_empty()), "url": url, "web": span, "fetched_at": fetched,
        "file": file, "item": item, "passages": passages, "updated_at": at });
    if missing { v["missing"] = true.into(); }
    Ok((packed(v), line))
}
