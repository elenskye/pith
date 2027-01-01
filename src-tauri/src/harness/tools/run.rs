//! 跑一批工具调用：照模型给的顺序分段，相邻的只读调用（最多 `Limits::parallel` 个一起）或相邻的子代理调用
//! （最多 `delegate::PARALLEL` 个一起）各自并成一段并行跑，写工具各自一段。`run_one` 照工具名分派：Pith 自有工具
//! 交给 `Env::pith`（和 MCP 同一条路），这里只包一层对话的东西（状态行、页图）；权限管的写工具交给 `perms::call`。

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Value;

use super::{ToolOut, Toolbox, short};
use crate::harness::{AskCard, Ctx, Step, calc, delegate};
use crate::harness::perms;
use crate::gateway::BAD_INPUT_KEY;

impl Toolbox {
    /// 照模型给的顺序分段执行：相邻的同类调用（都是只读，或都是 `delegate`）并在一段里并行，
    /// 跨类或碰到其他写工具先收尾上一段再接着跑。结果按原来的顺序。
    ///
    /// 主对话里的 `calculate` 接着这段对话编号（C1、C2……，回答里引 `[C1]`；`msgs` 是这一回到现在的整段对话）；
    /// 子代理里的 `calculate` 走 `run_one` 的无编号分支。
    pub fn run_all(&self, ctx: &Ctx, calls: &[(String, String, Value)], msgs: &[crate::gateway::Message], purpose: &str) -> Vec<ToolOut> {
        let mut results: Vec<Option<ToolOut>> = (0..calls.len()).map(|_| None).collect();
        let mut reads: Vec<usize> = Vec::new();
        let mut delegates: Vec<usize> = Vec::new();
        let flush_reads = |reads: &mut Vec<usize>, results: &mut Vec<Option<ToolOut>>| {
            for chunk in reads.chunks(ctx.limits.parallel.max(1)) {
                std::thread::scope(|s| {
                    let handles: Vec<_> = chunk.iter().map(|&i| (i, s.spawn(move || self.run_billed(ctx, &calls[i].1, &calls[i].2)))).collect();
                    for (i, h) in handles {
                        results[i] = Some(h.join().unwrap_or_else(|_| ToolOut::error("工具出了内部错误。")));
                    }
                });
            }
            reads.clear();
        };
        let flush_delegates = |delegates: &mut Vec<usize>, results: &mut Vec<Option<ToolOut>>| {
            if delegates.is_empty() {
                return;
            }
            // 有一个子代理交回就接着领下一项，慢的那几个照常跑。
            let next = AtomicUsize::new(0);
            std::thread::scope(|s| {
                let jobs = delegates.as_slice();
                let workers: Vec<_> = (0..jobs.len().min(delegate::PARALLEL)).map(|_| {
                    let next = &next;
                    s.spawn(move || {
                        let mut done = Vec::new();
                        while let Some(&i) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                            let (id, _, input) = &calls[i];
                            let result = catch_unwind(AssertUnwindSafe(|| delegate::run(ctx, self, id, input, purpose)))
                                .unwrap_or_else(|_| ToolOut::error("子代理出了内部错误。"));
                            done.push((i, result));
                        }
                        done
                    })
                }).collect();
                for worker in workers {
                    for (i, result) in worker.join().unwrap_or_default() {
                        results[i] = Some(result);
                    }
                }
            });
            delegates.clear();
        };
        // 下一个计算的编号（用到才数）
        let mut calc_next: Option<u32> = None;
        let readback = calls.iter().any(|(_, name, _)| matches!(name.as_str(), "pith_deck_readback" | "pith_report_readback"));
        for (i, (_, name, input)) in calls.iter().enumerate() {
            if readback && crate::decks::after_readback(name, input,
                ctx.env.deck_target(name, input).is_ok_and(|target| target.is_some()))
            {
                results[i] = Some(ToolOut::error(crate::decks::READBACK_ALONE));
                continue;
            }
            if ctx.cancel.load(Ordering::SeqCst) {
                results[i] = Some(ToolOut::error("已停止，工具没有执行。"));
                continue;
            }
            if name == "load_tools" && self.has(name) {
                results[i] = Some(self.request_load(input));
                continue;
            }
            if !self.has(name) && self.directory().iter().any(|e| e.name == name) {
                results[i] = Some(ToolOut {
                    loaded: vec![name.clone()],
                    ..ToolOut::ok("这个工具刚加载，照它的参数重新调用。", Step::new("search", format!("取工具 {name}")))
                });
                continue;
            }
            match self.read_only(name) {
                Some(true) if !(matches!(purpose, crate::agent::usage::PURPOSE_MAP_AI | crate::reader::ai::PURPOSE_READER_AI) && matches!(name.as_str(), "pith_web_search" | "pith_web_paper" | "pith_web_citations" | "pith_web_crawl" | "pith_web_map")) => {
                    flush_delegates(&mut delegates, &mut results);
                    if !self.delegated && name == "calculate" && input.get(BAD_INPUT_KEY).is_none() {
                        if ctx.cancel.load(Ordering::SeqCst) {
                            results[i] = Some(ToolOut::error("已停止，工具没有执行。"));
                        } else {
                            let next = calc_next.get_or_insert_with(|| {
                                let mut all = ctx.env.saved_calcs();
                                all.extend(crate::chat::calcs::seen_in(msgs).calcs);
                                all.keys().max().copied().unwrap_or(0) + 1
                            });
                            results[i] = Some(numbered_calc(input, next));
                        }
                    } else {
                        reads.push(i);
                    }
                }
                Some(false) if name == "delegate" => {
                    flush_reads(&mut reads, &mut results);
                    delegates.push(i);
                }
                Some(_) => {
                    flush_reads(&mut reads, &mut results);
                    flush_delegates(&mut delegates, &mut results);
                    results[i] = Some(self.run_billed(ctx, name, input));
                }
                None => results[i] = Some(ToolOut::error(format!("没有叫 {name} 的工具。"))),
            }
        }
        flush_reads(&mut reads, &mut results);
        flush_delegates(&mut delegates, &mut results);
        results.into_iter().map(|r| r.unwrap_or_else(|| ToolOut::error("工具没有执行。"))).collect()
    }

    fn request_load(&self, input: &Value) -> ToolOut {
        if let Some(raw) = input.get(BAD_INPUT_KEY) {
            return ToolOut::error(format!("参数不是完整的 JSON（可能被截断）：{}。重新调用一次。", raw.as_str().unwrap_or("")));
        }
        let Some(names) = input.get("names").and_then(Value::as_array).filter(|n| (1..=8).contains(&n.len()) && n.iter().all(Value::is_string)) else {
            return ToolOut::error("names 要写 1–8 个工具名。");
        };
        let directory = self.directory();
        let mut loaded = Vec::new();
        let mut unknown = Vec::new();
        for name in names.iter().filter_map(Value::as_str) {
            if directory.iter().any(|e| e.name == name) {
                if !loaded.iter().any(|n| n == name) {
                    loaded.push(name.to_string());
                }
            } else if self.has(name) {
                // 常驻工具已经可用。
                continue;
            } else {
                let mut similar: Vec<_> = directory.iter().map(|e| e.name).collect();
                let parts: Vec<_> = name.split('_').filter(|p| !p.is_empty()).collect();
                similar.sort_by_key(|s| {
                    let prefix = s.bytes().zip(name.bytes()).take_while(|(a, b)| a == b).count();
                    let overlap = parts.iter().filter(|p| s.contains(**p)).count();
                    std::cmp::Reverse((overlap, prefix))
                });
                let picked: Vec<_> = similar.into_iter().take(3).collect();
                if picked.is_empty() {
                    unknown.push(name.to_string());
                } else {
                    unknown.push(format!("{name}（相近：{}）", picked.join("、")));
                }
            }
        }
        let mut output = if loaded.is_empty() { "没有新增加载项。".to_string() } else { format!("已加载：{}", loaded.join("、")) };
        if !unknown.is_empty() {
            output.push_str(&format!("\n不认识：{}", unknown.join("、")));
        }
        // 过程行只写几个字（规则 0）：一件写名字，几件写件数
        let step = (!loaded.is_empty()).then(|| Step::new("search", if loaded.len() == 1 { format!("取工具 {}", loaded[0]) } else { format!("取工具 {} 件", loaded.len()) }));
        ToolOut { is_error: loaded.is_empty() && !unknown.is_empty(), output, loaded, step, ..Default::default() }
    }

    /// 跑一个，数这一次联网记了多少账（[`ToolOut::cost_usd`]）
    fn run_billed(&self, ctx: &Ctx, name: &str, input: &Value) -> ToolOut {
        let tally = crate::web::Tally::start();
        let mut r = self.run_one(ctx, name, input);
        r.cost_usd += tally.finish();
        r
    }

    fn run_one(&self, ctx: &Ctx, name: &str, input: &Value) -> ToolOut {
        if ctx.cancel.load(Ordering::SeqCst) {
            return ToolOut::error("已停止，工具没有执行。");
        }
        if let Some(raw) = input.get(BAD_INPUT_KEY) {
            return ToolOut::error(format!("参数不是完整的 JSON（可能被截断）：{}。重新调用一次。", raw.as_str().unwrap_or("")));
        }
        // 写的工具（文献库、换预设）：权限只在这一处查，真改库只经它（2.0.0 第 14 期）
        if self.level(name).is_some() && !perms::reads_only(name, input) {
            return perms::call(ctx, self, name, input);
        }
        if self.pith(name).is_some() {
            return self.run_pith(ctx, name, input);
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
            "list_directory" | "read_file" | "find_files" | "search_text" | "read_notebook"
            | "undo_round" => {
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
                    "read_notebook" => ("read", format!("读了 Notebook {}", path())),
                    _ => ("save", "撤销了上一回改的文件".to_string()),
                };
                match ctx.env.project(name, input, ctx.model.spec().vision(), !self.delegated) {
                    Ok(said) => ToolOut { artifacts: said.artifacts, ..ToolOut::ok(said.text, Step::new(kind, what)).with_images(said.images) },
                    Err(e) => ToolOut::error(e),
                }
            }
            n if self.engine_tools().any(|t| t.name() == n) => {
                let tool = self.engine_tools().find(|t| t.name() == n);
                let writer = tool.is_some_and(|t| t.writes);
                let mut shown = input.clone();
                for (_, slot) in tool.map(|t| t.spec.file_args(&mut shown)).unwrap_or_default() {
                    if let Some(title) = slot.as_str().and_then(|id| ctx.env.attachment_title(id)) {
                        *slot = serde_json::json!(title);
                    }
                }
                if n == "ppt_pages" && !ctx.model.spec().vision() {
                    shown["show"] = serde_json::json!(["check"]);
                }
                let (kind, what) = engine_step(n, &shown, writer);
                match ctx.env.engine(n, input, ctx.model.spec().vision(), !self.delegated, &crate::harness::writer_model(ctx)) {
                    Ok(said) => {
                        let what = said.data["draft"].as_str().and_then(|reference| crate::decks::split_ref(reference).ok())
                            .map_or(what, |(deck, _)| format!("改草稿 · {deck}"));
                        ToolOut { artifacts: said.artifacts, change: said.change, ..ToolOut::ok(said.text, Step::new(kind, what)).with_images(said.images) }
                    }
                    Err(e) => ToolOut::error(e),
                }
            }
            other => ToolOut::error(format!("没有叫 {other} 的工具。")),
        }
    }

    /// Pith 自有工具：交给 `Env::pith`（和 MCP 同一条路），对话这边加状态行，能看图的模型附图
    fn run_pith(&self, ctx: &Ctx, name: &str, input: &Value) -> ToolOut {
        let step = crate::harness::clear::step_for(ctx.model.spec());
        match crate::harness::clear::within(step, || ctx.env.pith(name, input, !self.delegated, &crate::harness::writer_model(ctx))) {
            Ok(out) => {
                let (kind, mut what) = pith_step(name, input, &out.data);
                let mut text = out.text;
                let mut images = Vec::new();
                if ctx.model.spec().vision() {
                    let (got, note) = ctx.env.pith_images(name, &out.data, !self.delegated);
                    if !got.is_empty() {
                        what.push_str(&format!("，看了 {} 张图", got.len()));
                        if !note.is_empty() {
                            text.push_str(&format!("\n\n{note}"));
                        }
                    }
                    images = got;
                }
                ToolOut::ok(text, Step::new(kind, what)).with_images(images)
            }
            Err(e) => {
                let mut out = ToolOut::error(crate::pith_tools::error_text(&e));
                if e.kind == "map_search_confirmation" {
                    out.step = Some(Step::new("ask", "要确认 · 到首页"));
                }
                out
            }
        }
    }
}

/// 状态行里 Pith 自有工具这一步怎么写
fn pith_step(name: &str, input: &Value, data: &Value) -> (&'static str, String) {
    let s = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
    let n = |k: &str| data[k].as_array().map_or(0, Vec::len);
    match name {
        "pith_search" if s("q").is_empty() => ("search", "看了看原文里有什么".into()),
        "pith_search" => ("search", format!("在原文和 Studio 里找「{}」：{} 处", short(&s("q"), 20), n("hits"))),
        "pith_read_source" => {
            let passage = input.get("passage").and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_i64().map(|n| format!("P{n}"))));
            let chapter = s("chapter");
            let what = match (passage, input.get("material").and_then(Value::as_i64)) {
                (Some(p), _) if s("scope") == "chapter" => format!("读了 {p} 所在的整章"),
                (Some(p), _) => format!("读了 {p} 的上下文"),
                (None, Some(_)) if !chapter.is_empty() => format!("读了「{}」一章", short(&chapter, 16)),
                (None, Some(m)) => format!("翻了翻材料 {m} 的目录"),
                _ => "读原文".into(),
            };
            ("read", what)
        }
        "pith_library_search" if s("q").is_empty() => ("lib", format!("翻了翻文献库：{} 条", n("items"))),
        "pith_library_search" => ("lib", format!("在文献库里找「{}」：{} 条", short(&s("q"), 20), n("items"))),
        "pith_library_item" => ("lib", format!("看了条目 {}", input.get("id").and_then(Value::as_i64).unwrap_or_default())),
        "pith_citation" => ("lib", "取了题录".into()),
        "pith_annotations" => ("lib", format!("看了标注：{} 条", data["total"].as_u64().unwrap_or_default())),
        "pith_web_search" => {
            let label = data["provider"].as_str().unwrap_or("联网");
            let count = data["count"].as_u64().unwrap_or_default();
            if data["kind"] == "academic" {
                ("web", format!("搜了论文「{}」（{label}，{count} 条）", short(&s("query"), 20)))
            } else {
                ("web", format!("在网上搜「{}」（{label}，{count} 条）", short(&s("query"), 20)))
            }
        }
        "pith_web_fetch" => {
            let site = data["site"].as_str().unwrap_or_default();
            ("web", if s("from").is_empty() { format!("取回了 {site} 的网页") } else { format!("接着读 {site} 的网页") })
        }
        "pith_web_paper" => ("web", "取题录".into()),
        "pith_web_citations" => ("web", "查引用".into()),
        "pith_web_paper_pdf" => ("web", "取论文全文".into()),
        "pith_web_crawl" => ("web", "爬站".into()),
        "pith_web_map" => ("web", "列网址".into()),
        "pith_web_find" => ("search", format!("在 {} 的网页里找「{}」", data["site"].as_str().unwrap_or_default(), short(&s("query"), 20))),
        "pith_skills" if s("name").is_empty() => ("lib", "看了技能名录".into()),
        "pith_skills" if !s("file").is_empty() => ("read", format!("读了 {} 的 {}", short(&s("name"), 30), short(&s("file"), 30))),
        "pith_skills" => ("read", format!("读了技能 {}", short(&s("name"), 30))),
        "pith_decks" => ("lib", if s("deck").is_empty() { "看了演示稿目录".into() } else { format!("看了演示稿 {}", s("deck")) }),
        "pith_deck_readback" => ("read", format!("读回了 {}", s("deck"))),
        "pith_deck_style" => ("read", "看了演示样式".into()),
        "pith_read" => ("read", format!("读了 {}", short(&s("target"), 40))),
        "pith_report_check" if data["scope"] == "cites" => ("read", match data["counts"]["missing"].as_u64().unwrap_or_default() {
            0 => format!("查了 {} 的引用", short(&s("folder"), 30)),
            missing => format!("查了 {} 的引用：缺 {missing} 条著录", short(&s("folder"), 30)),
        }),
        "pith_report_check" => ("read", match data["total"].as_u64().unwrap_or_default() {
            0 => format!("核对了 {} 的数字", short(&s("folder"), 30)),
            total => format!("核对了 {} 的数字：{total} 处", short(&s("folder"), 30)),
        }),
        "pith_format_spec" | "pith_format_plan" | "pith_format_apply" => format_step(name, input),
        _ => {
            let title = crate::pith_tools::spec(name).map_or(name, |t| t.title.as_str());
            let writes = crate::pith_tools::spec(name).is_some_and(|t| t.effects.writes != engine_core::tool::Writes::None);
            (if writes { "save" } else { "lib" }, title.to_string())
        }
    }
}

/// 排版工具的状态行
fn format_step(name: &str, input: &Value) -> (&'static str, String) {
    let s = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("");
    match name {
        "pith_format_spec" => match s("action") {
            "read" => ("read", "读了排版规范文档".into()),
            "save" => ("save", format!("存了排版规范「{}」", short(s("name"), 20))),
            "list" => ("lib", "看了已存的排版规范".into()),
            "get" => ("read", format!("看了规范「{}」", short(s("name"), 20))),
            "set" => ("save", format!("改了规范「{}」的 {}", short(s("name"), 16), s("requirement"))),
            "delete" => ("save", format!("删了规范「{}」", short(s("name"), 20))),
            _ => ("lib", "处理了排版规范".into()),
        },
        "pith_format_plan" => match s("action") {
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

/// 状态行里引擎工具这一步怎么写。`writer`：会交回新文件的工具（只预览的照「看」写，改的写「改了」，没有 file 的写「建了」）
fn engine_step(n: &str, input: &Value, writer: bool) -> (&'static str, String) {
    let s = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
    let file = s("file");
    let pages = pdf_pages(input);
    let preview = writer && input.get("check_only").and_then(Value::as_bool) == Some(true);
    // Word 的「第几页」是字（"2-4"）
    let word_pages = Some(s("pages")).filter(|p| !p.is_empty()).map(|p| format!(" 第 {p} 页")).unwrap_or_else(|| " ".into());
    match n {
        // 接着取清单的（`after`）不出文件
        "word_compare" => (if preview || !input["after"].is_null() { "lib" } else { "write" }, format!("对比了 {} 和 {}", s("old"), s("new"))),
        // `what: []` 只数页数，不出文件
        "word_update" if input.get("what").and_then(Value::as_array).is_some_and(|a| a.is_empty()) => ("lib", format!("数了 {file} 的页数")),
        "word_fill" if preview => ("lib", format!("预览了照 {file} 填的样子")),
        "ppt_create" if preview => ("lib", "预览了新文稿".into()),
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
        "ppt_chart" => ("write", format!("改了 {file} 的图表")),
        "image_prep" => ("write", format!("把 {file} 整理成了新图")),
        "image_render_svg" => ("write", format!("把 {file} 画成了 PNG")),
        "audio_prep" => match time_range(input) {
            Some(t) => ("write", format!("从 {file} 裁出了 {t}")),
            None => ("write", format!("把 {file} 转成了新录音")),
        },
        _ if writer && file.is_empty() => {
            let name = [s("name"), s(crate::engines::SAVE_AS)].into_iter().find(|v| !v.is_empty()).unwrap_or_else(|| "新文件".into());
            ("write", format!("建了 {}", short(&name, 40)))
        }
        _ if writer => ("write", format!("改了 {file}")),
        "pdf_read" => ("read", format!("读了 {file}{pages}")),
        "pdf_render" => ("read", format!("看了 {file}{pages}的页图")),
        "excel_pages" => ("read", format!("看了 {file} 打印出来的样子")),
        "excel_calc" => ("read", format!("让 Excel 算了 {file} 的公式")),
        "ppt_read" => ("read", format!("读了 {file}{}", word_pages.trim_end())),
        "ppt_template_info" if file.is_empty() => ("read", "看了自带模板".into()),
        "ppt_template_info" => ("read", format!("看了模板 {file}")),
        "ppt_pages" => {
            let show = input["show"].as_array();
            let how = [("images", "页图"), ("overview", "总览"), ("check", "体检")].into_iter()
                .filter(|(key, _)| show.map_or(*key != "overview", |a| a.iter().any(|v| v.as_str() == Some(key))))
                .map(|(_, label)| label).collect::<Vec<_>>().join(" / ");
            ("read", format!("看了 {file} 的{how}"))
        }
        "ppt_readback" => ("read", format!("读回了 {file}")),
        "word_pages" => ("read", format!("看了 {file}{word_pages}的页图")),
        "word_math" => ("read", format!("读了 {file} 的公式")),
        "word_count" => ("lib", format!("数了 {file} 的字")),
        "image_info" => ("lib", format!("看了 {file} 的尺寸和信息")),
        "image_crop" => ("read", format!("细看了 {file} 的一块")),
        "image_ocr" => ("read", format!("在本机识别了 {file} 里的字")),
        "audio_info" => ("lib", format!("看了 {file} 的时长和信息")),
        "audio_transcribe" => ("read", format!("在本机转写了 {file}")),
        "audio_transcribe_cloud" => ("read", format!("在云端转写了 {file}")),
        "audio_read" => ("read", format!("读了 {file} 的逐字稿{}", time_range(input).map(|t| format!(" {t}")).unwrap_or_default())),
        "pdf_find" | "txt_find" | "word_find" | "excel_find" | "ppt_find" | "image_find" | "audio_find" => ("search", format!("在 {file} 里找「{}」", short(&s("query"), 20))),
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

/// 录音的起止时间（参数里写的样子）：「12:30–13:00」「12:30 起」「到 13:00」
fn time_range(input: &Value) -> Option<String> {
    let g = |k: &str| input[k].as_str().map(str::trim).filter(|v| !v.is_empty());
    match (g("start"), g("end")) {
        (Some(a), Some(b)) => Some(format!("{a}–{b}")),
        (Some(a), None) => Some(format!("{a} 起")),
        (None, Some(b)) => Some(format!("到 {b}")),
        (None, None) => None,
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
        assert_eq!(step("ppt_read", json!({"file":"汇报.pptx","pages":"2-4"}), false), ("read", "读了 汇报.pptx 第 2-4 页".into()));
        assert_eq!(step("ppt_find", json!({"file":"汇报.pptx","query":"结论"}), false), ("search", "在 汇报.pptx 里找「结论」".into()));
        assert_eq!(step("ppt_pages", json!({"file":"汇报.pptx","show":["check"]}), false), ("read", "看了 汇报.pptx 的体检".into()));
        assert_eq!(step("ppt_template_info", json!({}), false), ("read", "看了自带模板".into()));
        assert_eq!(step("ppt_chart", json!({"file":"汇报.pptx"}), true), ("write", "改了 汇报.pptx 的图表".into()));
        assert_eq!(step("excel_edit", json!({ "file": "data/a.xlsx", "ops": [] }), true), ("write", "改了 data/a.xlsx".into()));
        assert_eq!(step("excel_edit", json!({ "file": "a.xlsx", "check_only": true }), true), ("lib", "预览了对 a.xlsx 的修改".into()));
        assert_eq!(step("excel_create", json!({ "name": "简报.xlsx", "sheets": [] }), true), ("write", "建了 简报.xlsx".into()));
        assert_eq!(step("word_create", json!({ "markdown": "# x", "save_as": "out/r.docx" }), true), ("write", "建了 out/r.docx".into()));
        assert_eq!(step("pdf_assemble", json!({ "files": ["a.pdf", "b.pdf"] }), true), ("write", "建了 新文件".into()));
        assert_eq!(step("excel_chart", json!({ "file": "a.xlsx", "edits": [{ "action": "add", "chart": { "type": "line", "data": "A1:B5" } }] }), true), ("write", "改了 a.xlsx".into()));
        assert_eq!(step("excel_chart", json!({ "file": "a.xlsx", "edits": [{ "action": "edit", "id": 1 }], "check_only": true }), true), ("lib", "预览了对 a.xlsx 的修改".into()));
        // 读的照旧
        assert_eq!(step("excel_read", json!({ "file": "a.xlsx" }), false), ("read", "读了 a.xlsx".into()));
        assert_eq!(step("excel_outline", json!({ "file": "a.xlsx" }), false), ("lib", "看了 a.xlsx 的目录".into()));
        // 1.2.0 的 Excel 工具：表格对象、图片照「改了」写，借本机 Excel 的两个各有一句
        assert_eq!(step("excel_table", json!({ "file": "a.xlsx", "ops": [{ "action": "add_table", "range": "A1:D9" }] }), true), ("write", "改了 a.xlsx".into()));
        assert_eq!(step("excel_image", json!({ "file": "a.xlsx", "ops": [{ "action": "add", "path": "logo.png", "at": "G2" }], "check_only": true }), true), ("lib", "预览了对 a.xlsx 的修改".into()));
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
        assert_eq!(step("word_count", json!({ "file": "a.docx" }), false), ("lib", "数了 a.docx 的字".into()));
        assert_eq!(step("word_compare", json!({ "old": "a.docx", "new": "b.docx", "after": { "offset": 300, "files": "x" } }), true), ("lib", "对比了 a.docx 和 b.docx".into()));
        for (n, what) in [("word_comment", "批注"), ("word_table", "表格"), ("word_image", "图片"), ("word_math_edit", "公式"), ("word_ref", "题注和引用")] {
            assert_eq!(step(n, json!({ "file": "a.docx", "ops": [] }), true), ("write", format!("改了 a.docx 的{what}")));
        }
        assert_eq!(step("word_clean", json!({ "file": "a.docx" }), true), ("write", "清了 a.docx".into()));
    }

    /// 图片、音频的每一件都有自己的一句，不落到「看了 …」「改了 …」
    #[test]
    fn image_and_audio_tools_have_their_own_lines() {
        let step = |n: &str, input: serde_json::Value, writer: bool| engine_step(n, &input, writer);
        let file = |f: &str| json!({ "file": f });
        for (n, f, writer, want) in [
            ("image_info", "a.heic", false, ("lib", "看了 a.heic 的尺寸和信息")),
            ("image_crop", "a.png", false, ("read", "细看了 a.png 的一块")),
            ("image_ocr", "a.png", false, ("read", "在本机识别了 a.png 里的字")),
            ("image_prep", "a.heic", true, ("write", "把 a.heic 整理成了新图")),
            ("image_render_svg", "图.svg", true, ("write", "把 图.svg 画成了 PNG")),
            ("audio_info", "访谈.m4a", false, ("lib", "看了 访谈.m4a 的时长和信息")),
            ("audio_prep", "访谈.m4a", true, ("write", "把 访谈.m4a 转成了新录音")),
            ("audio_transcribe", "访谈.m4a", false, ("read", "在本机转写了 访谈.m4a")),
            ("audio_transcribe_cloud", "访谈.m4a", false, ("read", "在云端转写了 访谈.m4a")),
            ("audio_read", "访谈.m4a", false, ("read", "读了 访谈.m4a 的逐字稿")),
        ] {
            assert_eq!(step(n, file(f), writer), (want.0, want.1.to_string()), "{n}");
        }
        assert_eq!(step("audio_prep", json!({ "file": "a.mp4", "start": "12:30", "end": "13:00" }), true), ("write", "从 a.mp4 裁出了 12:30–13:00".into()));
        assert_eq!(step("audio_read", json!({ "file": "a.mp3", "start": "1:00" }), false), ("read", "读了 a.mp3 的逐字稿 1:00 起".into()));
        assert_eq!(step("image_find", json!({ "file": "a.png", "query": "市场" }), false), ("search", "在 a.png 里找「市场」".into()));
        assert_eq!(step("audio_find", json!({ "file": "a.mp3", "query": "市场" }), false), ("search", "在 a.mp3 里找「市场」".into()));
    }
}
