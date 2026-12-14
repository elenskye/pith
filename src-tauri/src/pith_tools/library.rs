use rusqlite::OptionalExtension;
use serde_json::{Value, json};

use super::{Ctx, Failure, Out};
use crate::common::err;
use crate::kb::read::{self, Req};

pub(super) fn read_source(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let passage = args["passage"]
        .as_str()
        .map(|id| {
            read::handle(id)
                .filter(|&n| n > 0)
                .ok_or_else(|| Failure::Invalid("passage 请用正整数编号，如 P123".into()))
        })
        .transpose()?;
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
    let (text, next_passage) = ctx
        .state
        .with_db(|c| read::read_with_pages(c, &req))
        .map_err(|reason| {
            if reason.starts_with("没有编号 P") || reason.starts_with("没有材料 ") {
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

pub(super) fn search(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let q = args["q"].as_str().unwrap().trim();
    if q.is_empty() {
        return Err(Failure::Invalid("请给文献检索词".into()));
    }
    let limit = args["limit"].as_u64().unwrap() as usize;
    let hits = ctx
        .state
        .with_db(|c| crate::chat::env::search_library(c, q, limit))?;
    let mut text = String::from("## 文献条目（题录用 pith_citation）\n\n");
    let mut items = Vec::new();
    for h in hits {
        let year = h
            .year
            .map_or_else(String::new, |year| format!("（{year}）"));
        text.push_str(&format!(
            "- 条目 {} · {} · {}{year}\n",
            h.id, h.title, h.creator
        ));
        let mut item = json!({ "id": h.id, "title": h.title, "creator": h.creator,
            "container": h.container, "item_type": h.item_type });
        if let Some(year) = h.year {
            item["year"] = year.into();
        }
        items.push(item);
    }
    if items.is_empty() {
        text.push_str("没有找到文献条目。");
    }
    Ok(Out {
        text,
        data: json!({ "items": items }),
    })
}

pub(super) fn citation(args: &Value, ctx: &Ctx<'_>) -> Result<Out, Failure> {
    let ids = args["ids"].as_array().unwrap();
    if ids.is_empty() {
        return Err(Failure::Invalid("请至少给一个条目编号".into()));
    }
    let format = args["format"].as_str().unwrap();
    let (items, missing) = ctx.state.with_db(|c| {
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
        Ok((items, missing))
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
    Ok(Out {
        text,
        data: json!({ "format": format, "items": items, "missing": missing }),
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
    if chinese {
        let authors = authors.join("、");
        let year = item.year.map_or_else(String::new, |y| format!("（{y}）"));
        let container = if container.is_empty() {
            String::new()
        } else {
            format!("，{container}")
        };
        format!("{authors}{year}《{title}》{container}。")
    } else {
        let mut prefix = authors.join(", ");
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
