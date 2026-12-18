//! OpenAlex 题录、引用关系与缓存 PDF：计费和快照沿用联网工具。

use std::sync::atomic::AtomicBool;

use serde_json::{Value, json};

use super::{CallError, Web, call_metered, save_attachment, search::academic_results, shown};

pub(crate) fn lookup(web: &Web, db: &impl crate::kb::Db, tool: &str, args: &Value, conversation: Option<&str>, cancel: &AtomicBool) -> Result<(Value, String), String> {
    let (label, query) = if tool == "web_paper" {
        ("取论文信息", args["ids"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join("、"))
    } else {
        ("查引用关系", format!("{} · {} · 第 {} 页", args["id"].as_str().unwrap_or_default(), args["direction"].as_str().unwrap_or("cited_by"), args["page"].as_u64().unwrap_or(1)))
    };
    let out = call_metered(web, db, tool, args, label, conversation, cancel).map_err(CallError::message)?;
    let mut data = out.data;
    let saved = academic_results(web, db, &query, label, &data, conversation)?;
    let mut text = saved.text;
    if let Some(work) = data.get("work") {
        text = format!("《{}》 {}\n{text}", crate::kb::cite::defang(work["title"].as_str().unwrap_or_default()), query);
    }
    if let Some(missing) = data["missing"].as_array().filter(|v| !v.is_empty()) {
        text.push_str(&format!("\n没找到：{}", missing.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("、")));
    }
    if let Some(next) = data["next_page"].as_u64() {
        text.push_str(&format!("\n下一页用 pith_web_citations，保留其他参数，page 改为 {next}。"));
    }
    data["blocks"] = json!(saved.blocks.iter().map(|id| format!("W{id}")).collect::<Vec<_>>());
    data["urls"] = json!(saved.urls);
    data["count"] = json!(saved.count);
    data["provider"] = json!("OpenAlex");
    Ok((data, text))
}

pub(crate) fn pdf(web: &Web, db: &impl crate::kb::Db, args: &Value, conversation: Option<&str>, cancel: &AtomicBool) -> Result<(Value, String), String> {
    let out = call_metered(web, db, "web_paper_pdf", args, "取论文全文", conversation, cancel)
        .map_err(|e| e.message().replace("web_fetch", "pith_web_fetch"))?;
    let work = &out.data["work"];
    let id = work["id"].as_str().ok_or("没有 OpenAlex 编号。")?;
    let url = format!("https://content.openalex.org/works/{id}.pdf");
    let att = out.attachments.into_iter().next().ok_or("取回来了，但 PDF 原件没交回来。")?;
    let page = save_attachment(web, db, &url, &url, work["title"].as_str().unwrap_or_default(), att, conversation)?;
    let shown = db.with(|c| shown(c, page, None))?;
    Ok((json!({"page": page, "blocks": shown.blocks.iter().map(|id| format!("W{id}")).collect::<Vec<_>>(), "work": work, "provider": "OpenAlex"}), shown.text))
}
