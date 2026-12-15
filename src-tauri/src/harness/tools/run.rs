//! 跑一批工具调用：只读的（计算、查原文、查文献库、取网页）一批里并行跑，最多 `Limits::parallel` 个一起；
//! 问题卡、改东西的按顺序。`run_one` 照工具名分派。

use serde_json::Value;

use super::{KbRead, LibHit, TOOLS, ToolOut, Toolbox, WebAsk, WebSearchAsk, WebSearchKind, short};
use crate::harness::{AskCard, Ctx, Step, calc};
use crate::harness::perms;
use crate::gateway::BAD_INPUT_KEY;

impl Toolbox {
    /// 一批调用，照模型写的顺序：连着的只读调用并行（每次最多 `parallel` 个），碰到改东西的先把前面攒的只读批跑完、
    /// 再单独跑它（「先读再改」「先改再读」都照写的来）。结果按原来的顺序
    ///
    /// `calculate` 接着这段对话编号（C1、C2……，回答里引 `[C1]`；`msgs` 是这一回到现在的整段对话）
    pub fn run_all(&self, ctx: &Ctx, calls: &[(String, String, Value)], msgs: &[crate::gateway::Message]) -> Vec<ToolOut> {
        let mut results: Vec<Option<ToolOut>> = (0..calls.len()).map(|_| None).collect();
        // 攒着的只读批：第几个调用
        let mut batch: Vec<usize> = Vec::new();
        let flush = |batch: &mut Vec<usize>, results: &mut Vec<Option<ToolOut>>| {
            for chunk in batch.chunks(ctx.limits.parallel.max(1)) {
                let done: Vec<(usize, ToolOut)> = std::thread::scope(|s| {
                    let handles: Vec<_> = chunk.iter().map(|&i| (i, s.spawn(move || self.run_one(ctx, &calls[i].1, &calls[i].2)))).collect();
                    handles.into_iter().map(|(i, h)| (i, h.join().unwrap_or_else(|_| ToolOut::error("工具出了内部错误。")))).collect()
                });
                for (i, r) in done {
                    results[i] = Some(r);
                }
            }
            batch.clear();
        };
        // 下一个计算的编号（用到才数）
        let mut calc_next: Option<u32> = None;
        for (i, (_, name, input)) in calls.iter().enumerate() {
            if self.has(name) && name == "calculate" && input.get(BAD_INPUT_KEY).is_none() {
                let next = calc_next.get_or_insert_with(|| {
                    let mut all = ctx.env.saved_calcs();
                    all.extend(crate::chat::calcs::seen_in(msgs).calcs);
                    all.keys().max().copied().unwrap_or(0) + 1
                });
                results[i] = Some(numbered_calc(input, next));
                continue;
            }
            match self.read_only(name) {
                Some(true) => batch.push(i),
                Some(_) => {
                    flush(&mut batch, &mut results);
                    results[i] = Some(self.run_one(ctx, name, input));
                }
                None => results[i] = Some(ToolOut::error(format!("没有叫 {name} 的工具。"))),
            }
        }
        flush(&mut batch, &mut results);
        results.into_iter().map(|r| r.unwrap_or_else(|| ToolOut::error("工具没有执行。"))).collect()
    }

    fn run_one(&self, ctx: &Ctx, name: &str, input: &Value) -> ToolOut {
        if let Some(raw) = input.get(BAD_INPUT_KEY) {
            return ToolOut::error(format!("参数不是完整的 JSON（可能被截断）：{}。重新调用一次。", raw.as_str().unwrap_or("")));
        }
        // 写的工具（文献库、知识库、换预设）：权限只在这一处查，真改库只经它（2.0.0 第 14 期）
        if TOOLS.iter().any(|t| t.name == name && perms::managed(t)) {
            return perms::call(ctx, self, name, input);
        }
        let s = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
        match name {
            "calculate" => {
                let e = s("expression");
                match calc::eval(&e) {
                    Ok(v) => ToolOut::ok(format!("{e} = {v}"), Step::new("compute", format!("算了 {} = {v}", short(&e, 40)))),
                    Err(why) => ToolOut::error(format!("算不了：{why}")),
                }
            }
            "ask_user" => match AskCard::parse(input) {
                Ok(card) => {
                    let what = card.questions.first().map(|q| if q.header.is_empty() { short(&q.question, 24) } else { q.header.clone() }).unwrap_or_default();
                    let mut r = ToolOut::ok(crate::harness::ask::PLACEHOLDER, Step::new("ask", format!("问你：{what}")));
                    r.ask = Some(card);
                    r
                }
                Err(e) => ToolOut::error(e),
            },
            "update_plan" => match crate::harness::plan::parse(input) {
                Ok(items) => {
                    let mut r = ToolOut::ok(crate::harness::plan::said(&items), Step::new("think", ""));
                    r.step = None;
                    r.plan = Some(items);
                    r
                }
                Err(e) => ToolOut::error(e),
            },
            "conversation_read" => match ctx.env.conversation_read(&s("uid")) {
                Ok((title, text)) => ToolOut::ok(text, Step::new("read", format!("读了以前的「{}」", short(&title, 24)))),
                Err(e) => ToolOut::error(e),
            },
            "load_skill" => {
                let name = s("name");
                match ctx.env.skill(&name) {
                    Ok(text) => ToolOut::ok(text, Step::new("read", format!("读了技能 {}", short(&name, 30)))),
                    Err(e) => ToolOut::error(e),
                }
            }
            "project_init" => {
                let req: crate::project::init::Request = match serde_json::from_value(input.clone()) {
                    Ok(r) => r,
                    Err(e) => return ToolOut::error(format!("参数不对：{e}")),
                };
                match ctx.env.project_init(&req) {
                    Ok(text) => {
                        let what = if text.starts_with("起好了") { format!("起了项目「{}」", short(&req.name, 20)) } else { format!("挂上了项目「{}」", short(&req.name, 20)) };
                        ToolOut::ok(text, Step::new("save", what))
                    }
                    Err(e) => ToolOut::error(format!("项目没起成：{e}")),
                }
            }
            "list_directory" | "read_file" | "find_files" | "search_text" | "propose_skill"
            | "read_notebook" | "undo_round" => {
                let path = || {
                    if s("path").is_empty() {
                        "主文件夹".to_string()
                    } else {
                        short(&s("path"), 40)
                    }
                };
                let (kind, what) = match name {
                    "list_directory" => ("lib", format!("看了{}里有什么", if s("path").is_empty() { "主文件夹".to_string() } else { format!(" {} ", path()) })),
                    "read_file" => ("read", format!("读了 {}{}", path(), input.get("start_line").and_then(Value::as_u64).filter(|n| *n > 1).map(|n| format!(" 第 {n} 行起")).unwrap_or_default())),
                    "find_files" => ("search", format!("找了文件 {}", short(&s("pattern"), 30))),
                    "search_text" => ("search", format!("在项目里搜「{}」", short(&s("pattern"), 20))),
                    "propose_skill" => ("write", format!("提议写技能 {}", short(&s("name"), 30))),
                    "read_notebook" => ("read", format!("读了 Notebook {}", path())),
                    _ => ("save", "撤销了上一回改的文件".to_string()),
                };
                match ctx.env.project(name, input, ctx.model.spec().vision()) {
                    Ok(said) => {
                        let mut r =
                            ToolOut::ok(said.text, Step::new(kind, what)).with_images(said.images);
                        r.skill = said.card;
                        r
                    }
                    Err(e) => ToolOut::error(e),
                }
            }
            "library_search" => {
                let q = s("query");
                let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(8).clamp(1, 20) as usize;
                match ctx.env.library_search(&q, limit) {
                    Ok(hits) => ToolOut::ok(format_hits(&q, &hits), Step::new("lib", if q.is_empty() { format!("翻了翻文献库：{} 条", hits.len()) } else { format!("在文献库里找「{}」：{} 条", short(&q, 20), hits.len()) })),
                    Err(e) => ToolOut::error(format!("文献库查不了：{e}")),
                }
            }
            "library_item" => match input.get("id").and_then(Value::as_i64) {
                Some(id) => match ctx.env.library_item(id) {
                    Ok(text) => ToolOut::ok(text, Step::new("lib", format!("看了条目 {id}"))),
                    Err(e) => ToolOut::error(e),
                },
                None => ToolOut::error("要给条目号 id（library_search 给的）。"),
            },
            "kb_search" => {
                let q = s("query");
                let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(8).clamp(1, 20) as usize;
                match ctx.env.kb_search(&q, limit, ctx.model.spec().vision()) {
                    Ok(f) => {
                        let mut text = if q.is_empty() { "看了看原文里有什么".to_string() } else { format!("在原文里找「{}」：{} 段", short(&q, 20), f.hits) };
                        if !f.images.is_empty() {
                            text.push_str(&format!("，看了 {} 张图", f.images.len()));
                        }
                        ToolOut::ok(f.text, Step::new("search", text)).with_images(f.images)
                    }
                    Err(e) => ToolOut::error(format!("原文查不了：{e}")),
                }
            }
            "kb_read" => {
                let req = KbRead {
                    passage: input.get("passage").and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_i64().map(|n| n.to_string()))).and_then(|h| crate::kb::read::handle(&h)),
                    material: input.get("material").and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().trim_start_matches("材料").trim().parse().ok()))),
                    chapter: input.get("chapter").and_then(Value::as_str).map(str::to_string),
                    scope: if s("scope") == "chapter" { "chapter".into() } else { "context".into() },
                    around: input.get("around").and_then(Value::as_i64).unwrap_or(2),
                    translation: input.get("translation").and_then(Value::as_bool).unwrap_or(false),
                };
                let what = match (&req.passage, &req.material, req.scope.as_str()) {
                    (Some(p), _, "chapter") => format!("读了 P{p} 所在的整章"),
                    (Some(p), ..) => format!("读了 P{p} 的上下文"),
                    (None, Some(_), _) if req.chapter.is_some() => format!("读了「{}」一章", short(req.chapter.as_deref().unwrap_or(""), 16)),
                    (None, Some(m), _) => format!("翻了翻材料 {m} 的目录"),
                    _ => "读原文".into(),
                };
                match ctx.env.kb_read(&req) {
                    Ok(text) => ToolOut::ok(text, Step::new("read", what)),
                    Err(e) => ToolOut::error(e),
                }
            }
            n if self.engine_tools().any(|t| t.name() == n) => {
                let writer = self.engine_tools().any(|t| t.name() == n && t.writes);
                let (kind, what) = engine_step(n, input, writer);
                match ctx.env.engine(n, input, ctx.model.spec().vision()) {
                    Ok(said) => ToolOut::ok(said.text, Step::new(kind, what)).with_images(said.images),
                    Err(e) => ToolOut::error(e),
                }
            }
            "web_search" => {
                let q = s("query");
                let kind = match WebSearchKind::parse(input.get("kind").and_then(Value::as_str)) {
                    Ok(k) => k,
                    Err(e) => return ToolOut::error(e),
                };
                let recency = input.get("recency").and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
                let domains = input
                    .get("domains")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(str::to_string)
                    .collect();
                let max_results = input.get("max_results").and_then(Value::as_u64).unwrap_or(0) as usize;
                let ask = WebSearchAsk { query: q.clone(), kind, recency, domains, max_results };
                match ctx.env.web_search(&ask) {
                    Ok(r) => {
                        let label = crate::web::provider_label(&r.source);
                        let what = if kind == WebSearchKind::Academic {
                            format!("搜了论文「{}」（{label}，{} 条）", short(&q, 20), r.count)
                        } else {
                            format!("在网上搜「{}」（{label}，{} 条）", short(&q, 20), r.count)
                        };
                        ToolOut::ok(r.text, Step::new("web", what))
                    }
                    Err(e) => ToolOut::error(format!("没搜成：{e}")),
                }
            }
            "web_fetch" => {
                let from = input.get("from").and_then(Value::as_str).and_then(|h| h.trim().trim_start_matches(['W', 'w']).parse().ok());
                let flag = |k: &str| input.get(k).and_then(Value::as_bool).unwrap_or(false);
                let ask = WebAsk { url: s("url"), from, fresh: flag("fresh"), render: flag("render"), vision: ctx.model.spec().vision() };
                match ctx.env.web_fetch(&ask) {
                    Ok(r) => ToolOut::ok(r.text, Step::new("web", if from.is_some() { format!("接着读 {} 的网页", r.site) } else { format!("取回了 {} 的网页", r.site) })).with_images(r.images),
                    Err(e) => ToolOut::error(format!("这个网页没取到：{e}")),
                }
            }
            "web_find" => {
                let q = s("query");
                let under = input.get("under").and_then(Value::as_str);
                let max = input.get("max_hits").and_then(Value::as_u64).unwrap_or(20).clamp(1, 50) as usize;
                match ctx.env.web_find(&s("url"), &q, under, max) {
                    Ok((text, site)) => ToolOut::ok(text, Step::new("search", format!("在 {site} 的网页里找「{}」", short(&q, 20)))),
                    Err(e) => ToolOut::error(format!("没找成：{e}")),
                }
            }
            "format_spec" | "format_plan" | "format_apply" => {
                let (kind, what) = format_step(name, input);
                match ctx.env.format_tool(name, input) {
                    Ok(text) => ToolOut::ok(text, Step::new(kind, what)),
                    Err(e) => ToolOut::error(e),
                }
            }
            other => ToolOut::error(format!("没有叫 {other} 的工具。")),
        }
    }
}

/// 排版插件工具的状态行
fn format_step(name: &str, input: &Value) -> (&'static str, String) {
    let s = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("");
    match name {
        "format_spec" => match s("action") {
            "read" => ("read", "读了排版规范文档".into()),
            "save" => ("save", format!("存了排版规范「{}」", short(s("name"), 20))),
            "list" => ("lib", "看了已存的排版规范".into()),
            "get" => ("read", format!("看了规范「{}」", short(s("name"), 20))),
            "set" => ("save", format!("改了规范「{}」的 {}", short(s("name"), 16), s("requirement"))),
            "delete" => ("save", format!("删了规范「{}」", short(s("name"), 20))),
            _ => ("lib", "处理了排版规范".into()),
        },
        "format_plan" => match s("action") {
            "read" if !s("paragraphs").is_empty() => ("read", format!("读了论文第 {} 段", short(s("paragraphs"), 20))),
            "read" => ("read", "看了论文结构和片段".into()),
            "save" => ("save", "存了排版计划".into()),
            _ => ("lib", "处理了排版计划".into()),
        },
        _ => ("write", "应用了排版并核对".into()),
    }
}

/// 主对话里的一次计算：结果开头写这段对话里的编号（「C3 = 1+2 = 3」），出错的不占号
fn numbered_calc(input: &Value, next: &mut u32) -> ToolOut {
    let e = input.get("expression").and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
    match calc::eval(&e) {
        Ok(v) => {
            let n = *next;
            *next += 1;
            ToolOut::ok(format!("C{n} = {e} = {v}"), Step::new("compute", format!("算了 {} = {v}", short(&e, 40))))
        }
        Err(why) => ToolOut::error(format!("算不了：{why}")),
    }
}

fn format_hits(q: &str, hits: &[LibHit]) -> String {
    if hits.is_empty() {
        return format!("文献库里没有找到和「{q}」有关的条目。");
    }
    let mut out = format!("文献库里和「{q}」有关的 {} 条：\n", hits.len());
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
    out
}

/// 状态行里引擎工具这一步怎么写。`writer`：会交回新文件的工具（只预览的照「看」写，改的写「改了」，没有 file 的写「建了」）
fn engine_step(n: &str, input: &Value, writer: bool) -> (&'static str, String) {
    let s = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
    let file = s("file");
    let pages = pdf_pages(input);
    let preview = writer && input.get("check_only").and_then(Value::as_bool) == Some(true);
    // Word 的「第几页」是字（"2-4"）
    let word_pages = Some(s("pages")).filter(|p| !p.is_empty()).map(|p| format!(" 第 {p} 页")).unwrap_or_else(|| " ".into());
    match n {
        "word_compare" => (if preview { "lib" } else { "write" }, format!("对比了 {} 和 {}", s("old"), s("new"))),
        // `what: []` 只数页数，不出文件
        "word_update" if input.get("what").and_then(Value::as_array).is_some_and(|a| a.is_empty()) => ("lib", format!("数了 {file} 的页数")),
        "word_fill" if preview => ("lib", format!("预览了照 {file} 填的样子")),
        _ if preview => ("lib", format!("预览了对 {file} 的修改")),
        "pdf_split" => ("write", format!("从 {file}{pages}拆出了新文件")),
        "word_edit" if input.get("track").and_then(Value::as_bool) == Some(true) => ("write", format!("改了 {file}（修订）")),
        "word_update" => ("write", format!("让 Word 更新了 {file} 的目录和域")),
        "word_revise" => {
            let some = |k: &str| input.get(k).and_then(Value::as_array).is_some_and(|a| !a.is_empty());
            let how = match (s("all").as_str(), some("accept"), some("reject")) {
                ("accept", _, false) | ("", true, false) => "接受了",
                ("reject", false, _) | ("", false, true) => "拒绝了",
                _ => "处理了",
            };
            ("write", format!("{how} {file} 的修订"))
        }
        "word_comment" => ("write", format!("改了 {file} 的批注")),
        "word_clean" => ("write", format!("清了 {file}")),
        "word_table" => ("write", format!("改了 {file} 的表格")),
        "word_image" => ("write", format!("改了 {file} 的图片")),
        "word_math_edit" => ("write", format!("改了 {file} 的公式")),
        "word_note" => {
            // 引擎 1.2.0 把 `kind` 改名 `in`：两个都认
            let end = ["in", "kind"].iter().any(|k| input["ops"].as_array().into_iter().flatten().any(|o| o[*k] == "endnote"));
            ("write", format!("改了 {file} 的{}", if end { "脚注尾注" } else { "脚注" }))
        }
        "word_ref" => ("write", format!("改了 {file} 的题注和引用")),
        "word_fill" => ("write", format!("照 {file} 填了新文件")),
        _ if writer && file.is_empty() => {
            let name = [s("name"), s(crate::engines::SAVE_AS)].into_iter().find(|v| !v.is_empty()).unwrap_or_else(|| "新文件".into());
            ("write", format!("建了 {}", short(&name, 40)))
        }
        _ if writer => ("write", format!("改了 {file}")),
        "pdf_read" => ("read", format!("读了 {file}{pages}")),
        "pdf_render" => ("read", format!("看了 {file}{pages}的页图")),
        "excel_pages" => ("read", format!("看了 {file} 打印出来的样子")),
        "excel_calc" => ("read", format!("让 Excel 算了 {file} 的公式")),
        "word_pages" => ("read", format!("看了 {file}{word_pages}的页图")),
        "word_math" => ("read", format!("读了 {file} 的公式")),
        "word_check" => ("lib", format!("检查了 {file}")),
        "pdf_find" | "txt_find" | "word_find" | "excel_find" => ("search", format!("在 {file} 里找「{}」", short(&s("query"), 20))),
        "pdf_mathpix" => ("read", format!("用 Mathpix 识别了 {file}{pages}")),
        "pdf_ocr" => ("read", format!("在本机识别了 {file}{pages}")),
        "pdf_mathpix_quote" => ("lib", format!("问了 {file}{pages} 用 Mathpix 要多少钱")),
        "pdf_outline" | "txt_outline" | "word_outline" | "excel_outline" => ("lib", format!("看了 {file} 的目录")),
        "pdf_annotations" => ("lib", format!("看了 {file}{pages} 上的标注")),
        "pdf_info" => ("lib", format!("看了 {file} 的页数和信息")),
        "txt_info" => ("lib", format!("看了 {file} 的格式和信息")),
        "txt_read" => ("read", format!("读了 {file}{}", txt_range(input))),
        n if n.ends_with("_read") => ("read", format!("读了 {file}")),
        _ => ("lib", format!("看了 {file}")),
    }
}

/// 步骤里写的范围（txt_read）：「第 120–135 行」「「第3回」」「00:12:00 起」
fn txt_range(input: &Value) -> String {
    let g = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
    if let Some(l) = g("lines") {
        format!(" 第 {l} 行")
    } else if let Some(x) = g("section") {
        format!("「{}」", short(x, 16))
    } else if let Some(t) = g("time") {
        format!(" {t}")
    } else if let Some(c) = g("cues") {
        format!(" 第 {c} 条字幕")
    } else if let Some(p) = g("pages") {
        format!(" 第 {p} 页")
    } else {
        String::new()
    }
}

/// 步骤里写的页：「第 3–5 页」
fn pdf_pages(input: &Value) -> String {
    let pages: Vec<i64> = match input.get("pages").or_else(|| input.get("page")) {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_i64).collect(),
        Some(v) => v.as_i64().into_iter().collect(),
        None => Vec::new(),
    };
    match (pages.iter().min(), pages.iter().max()) {
        (Some(a), Some(b)) if a == b => format!(" 第 {a} 页"),
        (Some(a), Some(b)) => format!(" 第 {a}–{b} 页"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::engine_step;
    use serde_json::json;

    #[test]
    fn engine_writers_say_what_they_changed() {
        let step = |n: &str, input: serde_json::Value, writer: bool| engine_step(n, &input, writer);
        assert_eq!(step("excel_edit", json!({ "file": "data/a.xlsx", "changes": [] }), true), ("write", "改了 data/a.xlsx".into()));
        assert_eq!(step("excel_edit", json!({ "file": "a.xlsx", "check_only": true }), true), ("lib", "预览了对 a.xlsx 的修改".into()));
        assert_eq!(step("excel_create", json!({ "name": "简报.xlsx", "sheets": [] }), true), ("write", "建了 简报.xlsx".into()));
        assert_eq!(step("word_create", json!({ "markdown": "# x", "save_as": "out/r.docx" }), true), ("write", "建了 out/r.docx".into()));
        assert_eq!(step("pdf_assemble", json!({ "files": ["a.pdf", "b.pdf"] }), true), ("write", "建了 新文件".into()));
        assert_eq!(step("excel_chart", json!({ "file": "a.xlsx", "add": [{ "type": "line", "data": "A1:B5" }] }), true), ("write", "改了 a.xlsx".into()));
        assert_eq!(step("excel_chart", json!({ "file": "a.xlsx", "edit": [{ "chart": 1 }], "check_only": true }), true), ("lib", "预览了对 a.xlsx 的修改".into()));
        // 读的照旧
        assert_eq!(step("excel_read", json!({ "file": "a.xlsx" }), false), ("read", "读了 a.xlsx".into()));
        assert_eq!(step("excel_outline", json!({ "file": "a.xlsx" }), false), ("lib", "看了 a.xlsx 的目录".into()));
        // 1.2.0 的 Excel 工具：表格对象、图片照「改了」写，借本机 Excel 的两个各有一句
        assert_eq!(step("excel_table", json!({ "file": "a.xlsx", "add_tables": [{ "range": "A1:D9" }] }), true), ("write", "改了 a.xlsx".into()));
        assert_eq!(step("excel_image", json!({ "file": "a.xlsx", "add": [{ "path": "logo.png", "at": "G2" }], "check_only": true }), true), ("lib", "预览了对 a.xlsx 的修改".into()));
        assert_eq!(step("excel_calc", json!({ "file": "a.xlsx" }), false), ("read", "让 Excel 算了 a.xlsx 的公式".into()));
        assert_eq!(step("excel_pages", json!({ "file": "a.xlsx", "sheet": "预算" }), false), ("read", "看了 a.xlsx 打印出来的样子".into()));
        // 1.2.0 的 Word 工具
        assert_eq!(step("word_compare", json!({ "old": "初稿.docx", "new": "二稿.docx" }), true), ("write", "对比了 初稿.docx 和 二稿.docx".into()));
        assert_eq!(step("word_compare", json!({ "old": "a.docx", "new": "b.docx", "check_only": true }), true), ("lib", "对比了 a.docx 和 b.docx".into()));
        assert_eq!(step("word_pages", json!({ "file": "论文.docx", "pages": "2-4" }), false), ("read", "看了 论文.docx 第 2-4 页的页图".into()));
        assert_eq!(step("word_pages", json!({ "file": "论文.docx" }), false), ("read", "看了 论文.docx 的页图".into()));
        assert_eq!(step("word_update", json!({ "file": "论文.docx", "what": [] }), true), ("lib", "数了 论文.docx 的页数".into()));
        assert_eq!(step("word_update", json!({ "file": "论文.docx" }), true), ("write", "让 Word 更新了 论文.docx 的目录和域".into()));
        assert_eq!(step("word_edit", json!({ "file": "a.docx", "edits": [], "track": true }), true), ("write", "改了 a.docx（修订）".into()));
        assert_eq!(step("word_revise", json!({ "file": "a.docx", "all": "accept" }), true), ("write", "接受了 a.docx 的修订".into()));
        assert_eq!(step("word_revise", json!({ "file": "a.docx", "reject": [3] }), true), ("write", "拒绝了 a.docx 的修订".into()));
        assert_eq!(step("word_revise", json!({ "file": "a.docx", "accept": [1], "reject": [2] }), true), ("write", "处理了 a.docx 的修订".into()));
        assert_eq!(step("word_note", json!({ "file": "a.docx", "ops": [{ "op": "add", "in": "endnote" }] }), true), ("write", "改了 a.docx 的脚注尾注".into()));
        assert_eq!(step("word_note", json!({ "file": "a.docx", "ops": [{ "op": "add", "kind": "footnote" }] }), true), ("write", "改了 a.docx 的脚注".into()));
        assert_eq!(step("word_fill", json!({ "file": "模板.docx", "values": {} }), true), ("write", "照 模板.docx 填了新文件".into()));
        assert_eq!(step("word_fill", json!({ "file": "模板.docx", "check_only": true }), true), ("lib", "预览了照 模板.docx 填的样子".into()));
        assert_eq!(step("word_math", json!({ "file": "a.docx" }), false), ("read", "读了 a.docx 的公式".into()));
        assert_eq!(step("word_check", json!({ "file": "a.docx" }), false), ("lib", "检查了 a.docx".into()));
        for (n, what) in [("word_comment", "批注"), ("word_table", "表格"), ("word_image", "图片"), ("word_math_edit", "公式"), ("word_ref", "题注和引用")] {
            assert_eq!(step(n, json!({ "file": "a.docx", "ops": [] }), true), ("write", format!("改了 a.docx 的{what}")));
        }
        assert_eq!(step("word_clean", json!({ "file": "a.docx" }), true), ("write", "清了 a.docx".into()));
    }
}
