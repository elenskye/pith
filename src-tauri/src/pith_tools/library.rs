use rusqlite::OptionalExtension;
use serde_json::{Value, json};

use super::{Ctx, Failure, Out};
use crate::common::err;
use crate::import::intake::add;
use crate::kb::cite::{Handle, defang};
use crate::kb::read::{self, Req};
use crate::kb::{passages, retrieve};

pub(super) fn read_source(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let passage = match args["passage"].as_str().map(|id| Handle::given(id, Handle::P)) {
        None => None,
        Some(Some(Handle::P(n))) => Some(n),
        Some(Some(Handle::W(n))) => return read_web(n, args, ctx),
        Some(None) => return Err(Failure::Invalid("passage 写工具给的编号，如 P123、W45，没有前导零和正负号".into())),
    };
    let material = args["material"].as_i64();
    let chapter = args["chapter"].as_str().map(str::to_string);
    if passage.is_some() == material.is_some() || (passage.is_some() && chapter.is_some()) {
        return Err(Failure::Invalid(
            "请给 passage 或 material，章节名与 material 一起用".into(),
        ));
    }
    let req = Req {
        passage,
        material,
        chapter,
        scope: args["scope"].as_str().unwrap().into(),
        around: args["around"].as_i64().unwrap(),
        translation: args["translation"].as_bool().unwrap(),
    };
    let attached = attached(ctx)?;
    let (text, next_passage) = ctx.state.with_db(|c| {
        let materials = attached.as_ref().map(|keys| crate::maps::sources::scope(c, keys)).transpose()?;
        if let Some(id) = req.passage.filter(|_| req.around == 0 && req.scope == "context") {
            return alone(c, id, req.translation, materials.as_deref()).map(|text| (text, None));
        }
        read::read_with_pages(c, &req, materials.as_deref())
    }).map_err(|reason| {
        if reason == read::NOT_ATTACHED {
            Failure::Rejected(reason)
        } else if reason.starts_with("没有编号 P") || reason.starts_with("没有材料 ") {
            Failure::Missing
        } else {
            Failure::Failed(reason)
        }
    })?;
    let mut data = json!({ "markdown": text });
    if let Some(id) = passage {
        data["passage"] = id.into();
    }
    if let Some(id) = material {
        data["material"] = id.into();
    }
    if let Some(id) = next_passage {
        data["next_passage"] = format!("P{id}").into();
    }
    Ok(Out { data, text })
}

/// 导图小窗里只读挂在这张画布上的：挂着哪几本（别处不限，None）
fn attached(ctx: &Ctx<'_>) -> Result<Option<Vec<String>>, Failure> {
    let Some(scope) = ctx.map else { return Ok(None) };
    let gone = || Failure::Rejected(read::NOT_ATTACHED.into());
    let canvas = crate::maps::agent::read(&ctx.state.studio(), &scope.place.map, Some(scope.place.sheet)).map_err(|_| gone())?;
    if canvas.map != scope.place.map || canvas.id != scope.place.id {
        return Err(gone());
    }
    Ok(Some(canvas.sources))
}

/// 照 W 编号读存着的网页快照，不联网
fn read_web(id: i64, args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    if !args["material"].is_null() || !args["chapter"].is_null() {
        return Err(Failure::Invalid("请给 passage 或 material，章节名与 material 一起用".into()));
    }
    if args["translation"] == true {
        return Err(Failure::Invalid(format!("W{id} 是网页快照，没有对照译文，去掉 translation")));
    }
    let around = args["around"].as_u64().unwrap_or(0) as usize;
    let attached = attached(ctx)?;
    let near = ctx.state.with_db(|c| {
        let Some(near) = crate::web::near(c, id, around)? else { return Ok(Err(Failure::Missing)) };
        if let Some(keys) = &attached {
            let material = c.prepare_cached("SELECT id FROM kb_materials WHERE source_kind = 'web_page' AND source_ref = ?1").map_err(err)?
                .query_map([near.page.id.to_string()], |r| r.get::<_, i64>(0)).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)?;
            let scope = crate::maps::sources::scope(c, keys)?;
            if !material.iter().any(|id| scope.contains(id)) {
                return Ok(Err(Failure::Rejected(read::NOT_ATTACHED.into())));
            }
        }
        Ok(Ok(near))
    })??;
    let chapter = args["scope"] == "chapter";
    // 给出来的网址算这段对话里出现过的：照提示去取要取得到（App 重开后由 `web::seen_texts` 重新记）
    if let Some(host) = ctx.host {
        host.web().saw(if chapter { &near.url } else { &near.text });
    }
    if chapter {
        return Err(Failure::Invalid(if near.page.is_search() {
            format!("W{id} 是搜索摘要，不是网页正文，没有章。要读全文用 pith_web_fetch 取 {} ，不填 from", near.url)
        } else {
            format!("W{id} 是网页快照，没有章，scope 用 context。要接着读整页用 pith_web_fetch，from 填 W{id}，网址是 {}", near.url)
        }));
    }
    let kind = if near.page.is_search() { "搜索摘要" } else { "网页正文" };
    let data = json!({
        "markdown": near.text, "block": format!("W{id}"), "kind": kind, "url": near.url,
        "fetched_at": near.page.fetched_at, "blocks": near.blocks.iter().map(|n| format!("W{n}")).collect::<Vec<_>>(),
    });
    Ok(Out { text: near.text, data })
}

/// 一次最多交回几位作者
const CREATORS_PAGE: i64 = 300;

/// 从第 `from` 位（1 起）数一页。顺序就是署名次序，单栏姓名用改条目工具的 name。
fn creators(c: &rusqlite::Connection, id: i64, from: i64) -> Result<Vec<Value>, String> {
    let mut st = c.prepare_cached("SELECT role, family, given, literal FROM creators WHERE item_id=?1 ORDER BY position LIMIT ?2 OFFSET ?3").map_err(err)?;
    st.query_map([id, CREATORS_PAGE, from - 1], |r| {
        let mut v = json!({"role": r.get::<_, String>(0)?});
        for (i, key) in [(1, "family"), (2, "given"), (3, "name")] {
            if let Some(s) = r.get::<_, Option<String>>(i)? { v[key] = s.into(); }
        }
        Ok(v)
    }).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

/// 只读这一段（`around` 填 0），写法和带上下文的一样
fn alone(c: &rusqlite::Connection, id: i64, translation: bool, materials: Option<&[i64]>) -> Result<String, String> {
    let p = passages::get(c, id)?.ok_or_else(|| format!("没有编号 P{id} 的段落。"))?;
    if materials.is_some_and(|ids| !ids.contains(&p.material_id)) {
        return Err(read::NOT_ATTACHED.into());
    }
    let src = retrieve::source(c, p.material_id)?;
    let mut text = format!("{} [材料 {}] {}：\n\n[P{id}] {}{}\n{}", retrieve::title_line(&src), src.id, retrieve::locator(&p), retrieve::locator(&p), retrieve::physical_page(&p, Some(&src)), defang(&p.text));
    let mut pair = if translation { retrieve::pair_of(c, &p, &mut Default::default())? } else { Vec::new() };
    pair.retain(|q| materials.is_none_or(|ids| ids.contains(&q.material_id)));
    if !pair.is_empty() {
        let handles: Vec<String> = pair.iter().map(|q| format!("P{}", q.id)).collect();
        let body: Vec<&str> = pair.iter().map(|q| q.text.as_str()).collect();
        text.push_str(&format!("\n  对照 [{}]：{}", handles.join(", "), defang(&body.join("\n"))));
    }
    Ok(text)
}

pub(super) fn search(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let q = args["q"].as_str().unwrap().trim();
    let limit = args["limit"].as_u64().unwrap() as usize;
    let hits = ctx.state.with_db(|c| {
        // 写的是编号（DOI、ISBN、arXiv、PMID、条目号）：对上的那条在最前
        let mut hits = Vec::new();
        for id in crate::library::by_identifier(c, q)? {
            let d = crate::library::item_get(c, id)?;
            let creator = d.creators.first().map(|a| if d.creators.len() > 1 { format!("{} 等", a.name) } else { a.name.clone() }).unwrap_or_default();
            hits.push(crate::harness::tools::LibHit { id, title: d.title.unwrap_or_default(), creator, year: d.year, container: d.container_title.unwrap_or_default(), item_type: d.item_type, ..Default::default() });
        }
        for hit in crate::chat::env::search_library(c, q, limit)? {
            if !hits.iter().any(|h| h.id == hit.id) { hits.push(hit); }
        }
        hits.truncate(limit);
        crate::chat::env::with_pdfs(c, q, hits)
    })?;
    let mut items = Vec::new();
    for h in &hits {
        let mut item = json!({ "id": h.id, "title": h.title, "creator": h.creator,
            "container": h.container, "item_type": h.item_type, "pdfs": h.pdfs, "pages": h.pages });
        if let Some(year) = h.year {
            item["year"] = year.into();
        }
        items.push(item);
    }
    let mut text = hits_text(q, &hits);
    if hits.is_empty() && super::library_list::open(ctx)? {
        text.push_str(super::library_list::HINT);
    }
    Ok(Out {
        text,
        data: json!({ "items": items }),
    })
}

/// 文献库搜索的结果写成给模型看的：条目号、作者、年份、题名、出处，PDF 的编号和 PDF 里命中的页
pub(crate) fn hits_text(q: &str, hits: &[crate::harness::tools::LibHit]) -> String {
    if hits.is_empty() {
        return if q.is_empty() { "文献库里还没有条目。".into() } else { format!("文献库里没有找到和「{q}」有关的条目。") };
    }
    let mut out = if q.is_empty() { format!("文献库里最近的 {} 条：\n", hits.len()) } else { format!("文献库里和「{q}」有关的 {} 条：\n", hits.len()) };
    for h in hits {
        let year = h.year.map(|y| format!("（{y}）")).unwrap_or_default();
        let by = if h.creator.is_empty() { String::new() } else { format!("{} ", h.creator) };
        let container = if h.container.is_empty() { String::new() } else { format!(" · {}", h.container) };
        out.push_str(&format!("[条目 {}] {by}{year}《{}》{container} · {}\n", h.id, h.title, h.item_type));
        if !h.pdfs.is_empty() {
            out.push_str(&format!("   {}\n", h.pdfs.join("；")));
        }
        for p in &h.pages {
            out.push_str(&format!("   {p}\n"));
        }
    }
    if hits.iter().any(|h| !h.pages.is_empty()) {
        out.push_str("（PDF 里的字是后台读出来的，扫描页是本机识别的。");
        if crate::engines::has("pdf_read") {
            out.push_str("要读那几页用 pdf_read。");
        }
        out.push_str("）\n");
    }
    out.push_str("（题录、CSL-JSON 用 pith_citation，详情用 pith_library_item。）");
    out
}

pub(super) fn item(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let id = args["id"].as_i64().unwrap();
    let from = args["creators_from"].as_i64().unwrap_or(1).max(1);
    let found = ctx.state.with_db(|c| {
        // 名单、总数和 rev 出自同一刻
        let c = &*crate::common::Tx::begin(c)?;
        let Some((title, ty, at)) = c.query_row("SELECT title, item_type, updated_at FROM items WHERE id = ?1", [id], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        }).optional().map_err(err)? else {
            return Ok(None);
        };
        let total: i64 = c.query_row("SELECT COUNT(*) FROM creators WHERE item_id = ?1", [id], |r| r.get(0)).map_err(err)?;
        let group = creators(c, id, from)?;
        let last = from - 1 + group.len() as i64;
        let next = (!group.is_empty() && last < total).then_some(last + 1);
        // 接着取名单的那几页只给名单
        let mut text = if from > 1 { format!("[条目 {id}] {}", title.unwrap_or_default()) } else { crate::chat::env::describe_item(c, id)? };
        let pdfs = crate::chat::env::item_pdfs(c, id)?;
        if !pdfs.is_empty() {
            let how = if crate::engines::has("pdf_read") { "（用 pdf_read、pdf_find 读）" } else { "" };
            text.push_str(&format!("\nPDF：{}{how}", pdfs.join("；")));
        }
        let rev = crate::library::item_rev(c, id)?;
        text.push_str(&format!("\n更新于 {at}\nrev={rev}"));
        if !group.is_empty() {
            if total > CREATORS_PAGE { text.push_str(&format!("\n作者共 {total} 位，这里是第 {from}–{last} 位")); }
            text.push_str(&format!("\ncreators={}", json!(group)));
        } else if from > 1 {
            text.push_str(&format!("\n作者共 {total} 位，第 {from} 位起没有了。"));
        }
        if let Some(next) = next { text.push_str(&format!("\n（接着取：pith_library_item 的 creators_from={next}。）")); }
        let mut data = json!({ "id": id, "item_type": ty, "updated_at": at, "rev": rev, "pdfs": pdfs, "creators": group, "creators_total": total });
        if let Some(next) = next { data["creators_next"] = next.into(); }
        Ok(Some(Out { text, data }))
    })?;
    match found {
        Some(out) => Ok(out),
        None if super::library_list::open(ctx)? => Err(Failure::Alike(super::library_list::HINT.into())),
        None => Err(Failure::Missing),
    }
}

pub(super) fn citation(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let ids = args["ids"].as_array().unwrap();
    if ids.is_empty() {
        return Err(Failure::Invalid("请至少给一个条目编号".into()));
    }
    let format = args["format"].as_str().unwrap();
    let (items, missing, keys) = ctx.state.with_db(|c| {
        // 题录和键出自同一刻
        let c = &*crate::common::Tx::begin(c)?;
        let mut uid = c
            .prepare_cached("SELECT uid FROM items WHERE id = ?1 AND deleted_at IS NULL")
            .map_err(err)?;
        let mut found = Vec::new();
        let mut missing = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for id in ids
            .iter()
            .map(|value| value.as_i64().unwrap())
            .filter(|&id| seen.insert(id))
        {
            match uid
                .query_row([id], |r| r.get::<_, String>(0))
                .optional()
                .map_err(err)?
            {
                Some(uid) => found.push((id, uid)),
                None => missing.push(id),
            }
        }
        let all = crate::bibtex::Keys::load(c)?;
        let keys: Vec<(i64, String)> = found
            .iter()
            .filter_map(|(id, _)| Some((*id, all.get(*id)?.to_string())))
            .collect();
        let items = if format == "brief" {
            found
                .into_iter()
                .map(|(id, _)| {
                    let item = crate::library::item_get(c, id)?;
                    Ok(brief(&item)
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .into())
                })
                .collect::<Result<Vec<Value>, String>>()?
        } else {
            let mut csl = crate::word::csl::items_csl(
                c,
                &found.iter().map(|(_, uid)| uid.clone()).collect(),
            )?;
            found
                .into_iter()
                .filter_map(|(_, uid)| csl.remove(&uid))
                .collect()
        };
        Ok((items, missing, keys))
    })?;
    if items.is_empty() {
        return Err(Failure::Missing);
    }
    let mut text = if format == "brief" {
        items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("\n\n")
    } else {
        format!(
            "```json\n{}\n```",
            serde_json::to_string_pretty(&items).map_err(err)?
        )
    };
    if !missing.is_empty() {
        text.push_str(&format!(
            "\n\n未找到条目 {}。",
            missing
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join("、")
        ));
    }
    // 题录原样不动，键另起一段
    let listed: Vec<String> = keys.iter().map(|(id, key)| format!("{id} → {key}")).collect();
    text.push_str(&format!("\n\n引用键：{}", listed.join("；")));
    let keys: serde_json::Map<String, Value> = keys.into_iter().map(|(id, key)| (id.to_string(), key.into())).collect();
    Ok(Out {
        text,
        data: json!({ "format": format, "items": items, "missing": missing, "keys": keys }),
    })
}

fn brief(item: &crate::library::ItemDetail) -> String {
    let title = item.title.as_deref().unwrap_or("无题");
    let chinese = item
        .language
        .as_deref()
        .is_some_and(|lang| lang.to_ascii_lowercase().starts_with("zh"))
        || (item.language.is_none() && title.chars().any(concept_engine::text::is_cjk));
    let mut authors: Vec<_> = item
        .creators
        .iter()
        .filter(|c| matches!(c.role.as_str(), "author" | "bookAuthor"))
        .map(|c| c.name.as_str())
        .collect();
    if authors.is_empty() {
        authors.extend(
            item.creators
                .iter()
                .filter(|c| c.role == "editor")
                .map(|c| c.name.as_str()),
        );
    }
    let container = item.container_title.as_deref().unwrap_or_default();
    // 名单太长的列前几位和总数；完整的在 CSL、BibTeX 里
    let people = authors.len();
    let many = people > add::WHOLE;
    if many { authors.truncate(add::FIRST); }
    if chinese {
        let mut authors = authors.join("、");
        if many { authors.push_str(&format!("等 {people} 人")); }
        let year = item.year.map_or_else(String::new, |y| format!("（{y}）"));
        let container = if container.is_empty() {
            String::new()
        } else {
            format!("，{container}")
        };
        format!("{authors}{year}《{title}》{container}。")
    } else {
        let mut prefix = authors.join(", ");
        if many { prefix.push_str(&format!(", et al. [{people} authors]")); }
        if let Some(year) = item.year {
            if !prefix.is_empty() {
                prefix.push(' ');
            }
            prefix.push_str(&format!("({year})"));
        }
        if !prefix.is_empty() {
            prefix.push(' ');
        }
        let container = if container.is_empty() {
            String::new()
        } else {
            format!(" {container}.")
        };
        format!("{prefix}{title}.{container}")
    }
}

/// 预览和确认时都按引擎读文件的权限解析，防止等待期间路径改指别处。
pub(crate) fn original(studio: &crate::Studio, file: &str, cloud: bool) -> Result<std::path::PathBuf, String> {
    let home = crate::project::home();
    let (path, _) = super::engine::input_file(studio, &home, file, cloud)?;
    let root = crate::project::roots::real(&studio.root);
    // 写成绝对路径的也一样：Studio 里的原件不经软链接取
    let given = std::path::Path::new(file.trim());
    if let Ok(rel) = given.strip_prefix(&studio.root).or_else(|_| given.strip_prefix(&root))
        && !rel.to_str().is_some_and(|rel| crate::studio_index::current(studio, rel).is_ok_and(|f| f.is_some()))
    {
        return Err("找不到 Studio 路径，不能用软链接。".into());
    }
    // 显式原件可取 Sources，仍要拦住里面的数据目录副本。
    if path.starts_with(&root) {
        if path.starts_with(crate::project::roots::real(&studio.library())) || studio.in_decks(&path)
            || path.ancestors().take_while(|d| *d != root).any(|d| crate::import::intake::data_dir_kind(d).is_some())
        {
            return Err("不能从文献库或数据目录取原件。".into());
        }
    } else if let Some(reason) = crate::import::intake::forbidden(&path, &home, studio.data.as_deref().unwrap_or(&root), studio) {
        return Err(reason);
    }
    if crate::edit::content_type_of(&crate::paths::extension_lowercase(&path)).is_none() {
        return Err("file 不是文献库支持的附件类型。".into());
    }
    Ok(path)
}
