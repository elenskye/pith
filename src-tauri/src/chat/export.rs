//! Pith 的对话写成 Markdown（3.0.0）：Studio 的 `Chats/Pith/<开始日期> <标题> <uid 后 6 位>.md`，是脉上的点。
//!
//! - 每回答完一回（存好以后）、换支、改标题、撤销改动以后在后台写（`start`）；写不成只记日志。
//! - 同一段对话始终是同一个文件：库里记着它的相对路径（`conversations.path`），标题变了就改名（新名字被占着就留原名）。
//!   文件不在了（站主挪走、删了）就照现在的名字新写一份。
//! - 内容：头部 YAML（`id`、`client: pith`、`model`、`created`、`updated`、`title`、`sources`、`notes`）。
//!   `sources` 记这一支引过的编号，`notes` 记主对话和子代理存出、仍在 Studio 的笔记。正文是看着的这一支，站主和回答交替
//!   （`## 你` / `## Pith`），回答里的 `[n]` 照原样；文末「出处」列这一支引过的（编号 → 题名、位置、网址）。工具过程不写。
//! - 删对话只删库里的，这份文件留着。

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

use super::store::{self, Conversation};
use crate::common::err;
use crate::gateway::{Message, Part, catalog};
use crate::studio::Studio;

/// YAML 里的一个值：一律写成双引号字符串
fn quoted(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// 文件名：`<开始日期（本地）> <标题> <uid 后 6 位>.md`
pub fn file_name(conv: &Conversation) -> String {
    let date = crate::text::local_day(&conv.created_at);
    let date = date.as_str();
    let title = crate::originals::cap_to(&crate::originals::clean(&conv.title), 100);
    let tail: String = conv.uid.chars().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect();
    [date, title.as_str(), tail.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ") + ".md"
}

/// 一条回答的正文：段落连起来（开头的 `[结论]` 记号不写进去，3.4.0 第 4 期）
fn answer_text(body: &Value) -> String {
    let text = body.get("paragraphs").and_then(Value::as_array).map(|ps| ps.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n\n")).unwrap_or_default();
    crate::harness::confront::strip(&text).to_string()
}

/// 回答下面的反方意见：一轮一节，标模型和第几轮
fn rebuttals_text(body: &Value) -> String {
    let rs: Vec<crate::harness::confront::Rebuttal> = body.get("rebuttals").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    let many = rs.len() > 1;
    rs.iter()
        .filter(|r| !r.text.trim().is_empty())
        .map(|r| {
            let who = if r.label.is_empty() { &r.model } else { &r.label };
            let round = if many { format!(" · 第 {} 轮", r.round) } else { String::new() };
            format!("\n### 反方 · auditor · {who}{round}\n\n{}\n", r.text.trim())
        })
        .collect()
}

/// 整段对话的 Markdown
fn render(conv: &Conversation, studio: &Studio) -> Result<String, String> {
    let last = conv.messages.iter().rev().filter(|m| m.author != "you")
        .map(|m| &m.body)
        .find(|b| ["apiModel", "model"].iter().any(|k| b[k].as_str().is_some_and(|s| !s.is_empty())));
    let model = last.and_then(|body| {
        if let Some(api) = body["apiModel"].as_str().filter(|s| !s.is_empty()) {
            return Some(api);
        }
        let label = body["model"].as_str()?;
        // 老回答只存了显示名。只有模型清单能唯一对上时，才补官方编号。
        let models = catalog::models();
        let mut matches = models.iter().filter(|m| m.label == label || m.api_model == label).map(|m| m.api_model);
        matches.next().filter(|first| matches.all(|next| next == *first))
    }).unwrap_or("");
    let mut out = String::from("---\n");
    for (k, v) in [("id", conv.uid.as_str()), ("client", "pith"), ("model", model), ("created", conv.created_at.as_str()), ("updated", conv.updated_at.as_str()), ("title", conv.title.as_str())] {
        out.push_str(&format!("{k}: {}\n", quoted(v)));
    }
    let mut seen = HashSet::new();
    let handles: Vec<_> = conv.messages.iter().filter(|m| m.author != "you")
        .flat_map(|m| m.body["cites"].as_array().into_iter().flatten())
        .filter_map(|cite| cite["handle"].as_str())
        .filter(|handle| seen.insert(*handle)).collect();
    let mut note_ids = Vec::new();
    let mut seen = HashSet::new();
    for m in conv.messages.iter().filter(|m| m.author != "you") {
        let turns: Vec<Message> = serde_json::from_value(m.body["transcript"].clone()).unwrap_or_default();
        let mut calls = BTreeMap::new();
        for part in turns.iter().flat_map(|turn| &turn.parts) {
            match part {
                Part::ToolCall { call_id, name, .. } if matches!(name.as_str(), "pith_save_note" | "delegate") => {
                    calls.insert(call_id, name.as_str());
                }
                Part::ToolResult { call_id, output, is_error, .. } => match calls.remove(call_id) {
                    Some("pith_save_note") if !is_error => {
                        // Ask 确认后同一个结果前面会多一句确认文字。
                        if let Some((id, _)) = output.lines().next().and_then(|line| line.split_once("已存笔记 "))
                            .and_then(|(_, rest)| rest.split_once(" · "))
                            && crate::notes::id_parts(id).is_some() && seen.insert(id.to_string())
                        {
                            note_ids.push(id.to_string());
                        }
                    }
                    Some("delegate") if !is_error => {
                        let result: Value = serde_json::from_str(output).unwrap_or_default();
                        for item in result["产出"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                            if let Some((id, path)) = item.split_once(" · ")
                                && path.starts_with("Notes/")
                                && crate::notes::id_parts(id).is_some() && seen.insert(id.to_string())
                            {
                                note_ids.push(id.to_string());
                            }
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }
    if !note_ids.is_empty() {
        // 按编号核对，笔记改名后仍能认出；从对话或 Studio 日志撤回新建后，文件均已移除。
        let existing: HashSet<_> = crate::notes::scan(studio)?.into_iter().filter_map(|n| n.id).collect();
        note_ids.retain(|id| existing.contains(id));
    }
    out.push_str(&format!("sources: {}\nnotes: {}\n---\n", serde_json::json!(handles), serde_json::json!(note_ids)));
    let mut sources: BTreeMap<usize, String> = BTreeMap::new();
    for m in &conv.messages {
        if m.author == "you" {
            let text = m.body.get("text").and_then(Value::as_str).unwrap_or("").trim();
            if !text.is_empty() {
                out.push_str(&format!("\n## 你\n\n{text}\n"));
            }
            let attachments = super::refs::of_message(m);
            if attachments.iter().any(|r| r.kind == "file") {
                out.push('\n');
                for r in attachments.iter().filter(|r| r.kind == "file") {
                    out.push_str(&format!("- 附件：{}\n", r.title));
                }
            }
            continue;
        }
        let text = answer_text(&m.body);
        let rebuttals = rebuttals_text(&m.body);
        // 正文和反方都空才跳过（auditor 交回后就停了的，正文空、反方照样有）
        if text.trim().is_empty() && rebuttals.is_empty() {
            continue;
        }
        out.push_str("\n## Pith\n");
        if !text.trim().is_empty() {
            out.push_str(&format!("\n{}\n", text.trim()));
        }
        out.push_str(&rebuttals);
        for c in m.body.get("cites").and_then(Value::as_array).into_iter().flatten() {
            let Some(n) = c.get("n").and_then(Value::as_u64) else { continue };
            let s = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
            let src = if s("kind") == "网页" { format!("「{}」", s("src")) } else { s("src") };
            let line = [src, s("loc"), s("url")].into_iter().filter(|x| !x.is_empty() && x != "「」").collect::<Vec<_>>().join(" ");
            sources.entry(n as usize).or_insert(line);
        }
    }
    if !sources.is_empty() {
        out.push_str("\n## 出处\n\n");
        for (n, line) in sources {
            out.push_str(&format!("[{n}] {line}\n"));
        }
    }
    Ok(out)
}

/// 重写当前分支的 Markdown。调用方持有 Studio 写锁。
fn write(c: &Connection, studio: &Studio, uid: &str) -> Result<String, String> {
    let conv = store::get(c, uid)?;
    let text = render(&conv, studio)?;
    let dir = studio.chats("Pith");
    studio.check_decks_write(&dir)?;
    // Chats、Chats/Pith 逐级须是实际文件夹（不跟着软链接写到 Studio 外面）
    crate::studio::real_dirs(&studio.root, "Chats/Pith")?;
    let want = dir.join(file_name(&conv));
    let had: Option<String> = c.query_row("SELECT path FROM conversations WHERE uid = ?1", [uid], |r| r.get(0)).optional().map_err(err)?.flatten();
    let chats = studio.root.join("Chats");
    let old = had.as_deref().and_then(|r| studio.abs(r))
        .filter(|p| p.symlink_metadata().is_ok_and(|m| m.is_file()) && p.parent().is_some_and(|d| crate::studio::real_chain(&chats, d)));
    // 标题变了：改名（新名字被别的文件占着就留原名）
    let target = match old {
        Some(p) if p != want && std::fs::symlink_metadata(&want).is_err() && std::fs::rename(&p, &want).is_ok() => want,
        Some(p) => p,
        None => {
            let (stem, ext) = crate::originals::split_name(&want.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            dir.join(crate::originals::unique(&dir, &stem, &ext, None))
        }
    };
    studio.check_decks_write(&target)?;
    let tmp = dir.join(format!(".incoming-{}", crate::common::new_uid()?));
    std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &target)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("写不进 Chats/Pith：{e}")
    })?;
    let rel = studio.rel(&target).ok_or("位置不对")?;
    if had.as_deref() != Some(rel.as_str()) {
        c.execute("UPDATE conversations SET path = ?2 WHERE uid = ?1", params![uid, rel]).map_err(err)?;
    }
    Ok(rel)
}

/// 后台写（不挡回答、不挡界面）；写不成只记日志
pub fn start(app: &crate::AppHandle, uid: &str) {
    use tauri::Manager;
    let (app, uid) = (app.clone(), uid.to_string());
    std::thread::spawn(move || {
        let state = app.state::<crate::AppState>();
        let studio = state.studio();
        let done = crate::notes::WriteGuard::take(&studio).and_then(|_guard| {
            state.with_db(|c| write(c, &studio, &uid))
        });
        if let Err(e) = done {
            eprintln!("对话没写成 Markdown：{e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 文件名上的日期是本地的那一天，不是 UTC 的（真窗口里半夜开的对话写成了前一天）
    #[test]
    fn the_file_name_uses_the_local_day() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        let (utc, local): (String, String) = c.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), date('now', 'localtime')", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(crate::text::local_day(&utc), local);
        // 东八区：UTC 的 16:31 已经是第二天
        let offset: i64 = c.query_row("SELECT CAST(round((julianday('2026-06-01 12:00:00', 'localtime') - julianday('2026-06-01 12:00:00')) * 24) AS INTEGER)", [], |r| r.get(0)).unwrap();
        if offset == 8 {
            assert_eq!(crate::text::local_day("2026-12-12T16:31:56.336Z"), "2026-12-13");
            assert_eq!(crate::text::local_day("2026-12-12T15:59:59.000Z"), "2026-12-12");
        }
        // 认不出的时间不崩，日期留空
        assert_eq!(crate::text::local_day("不是时间的字"), "");
        assert_eq!(crate::text::local_day(""), "");
    }
    use crate::db::tests::{memory_db, temp_dir};
    use serde_json::json;

    const NOW: &str = "2026-11-25T10:00:00.000Z";

    fn reply(text: &str, cites: Value) -> Value {
        json!({ "steps": [{ "agent": "think", "text": "工具过程" }], "paragraphs": text.split("\n\n").collect::<Vec<_>>(), "cites": cites, "model": "日常模型", "apiModel": "deepseek-flash", "transcript": [] })
    }

    fn files(s: &Studio) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(s.chats("Pith")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    /// 回答完写一份：你和 Pith 交替、[n] 保留、文末出处；同一段对话只有一份，改标题跟着改名，换支写看着的那一支，删对话文件还在
    /// Chats/Pith 链到 Decks 里：自动导出不往里写
    #[test]
    fn export_refuses_a_chats_folder_linked_into_decks() {
        let c = memory_db();
        let dir = temp_dir("chat-export-decks");
        let s = Studio::new(dir.join("Studio"));
        s.ensure().unwrap();
        let _guard = crate::notes::WriteGuard::take(&s).unwrap();
        let target = s.decks().join("A/.pith");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::create_dir_all(s.root.join("Chats")).unwrap();
        let _ = std::fs::remove_dir_all(s.chats("Pith"));
        std::os::unix::fs::symlink(&target, s.chats("Pith")).unwrap();
        let uid = store::create(&c, "题目", NOW).unwrap();
        store::add_message(&c, &uid, "you", &json!({ "text": "问" }), NOW).unwrap();
        store::add_message(&c, &uid, store::ASSISTANT, &reply("答。", json!([])), NOW).unwrap();
        assert!(write(&c, &s, &uid).unwrap_err().contains("Decks"));
        assert_eq!(std::fs::read_dir(&target).unwrap().count(), 0);
    }

    /// Chats 是指到 Studio 外面的软链接：不建 Chats/Pith、不写
    #[test]
    fn export_refuses_a_symlinked_chats_folder() {
        let c = memory_db();
        let dir = temp_dir("chat-export-symlink");
        let s = Studio::new(dir.join("Studio"));
        s.ensure().unwrap();
        let _guard = crate::notes::WriteGuard::take(&s).unwrap();
        let outside = dir.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::remove_dir_all(s.root.join("Chats")).unwrap();
        std::os::unix::fs::symlink(&outside, s.root.join("Chats")).unwrap();
        let uid = store::create(&c, "题目", NOW).unwrap();
        store::add_message(&c, &uid, "you", &json!({ "text": "问" }), NOW).unwrap();
        store::add_message(&c, &uid, store::ASSISTANT, &reply("答。", json!([])), NOW).unwrap();
        assert!(write(&c, &s, &uid).unwrap_err().contains("实际文件夹"));
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    }

    #[test]
    fn answered_conversations_are_written_as_markdown() {
        let c = memory_db();
        let dir = temp_dir("chat-export");
        let s = Studio::new(dir.join("Studio"));
        let _guard = crate::notes::WriteGuard::take(&s).unwrap();
        let uid = store::create(&c, "分工为什么受市场范围限制", NOW).unwrap();
        let tail: String = uid.chars().skip(uid.chars().count() - 6).collect();
        store::add_message(&c, &uid, "you", &json!({ "text": "斯密怎么说？" }), NOW).unwrap();
        let cite = json!([{ "n": 1, "handle": "P17", "kind": "原文", "src": "《国富论》 斯密", "loc": "第 1 篇第 3 章 · 第 17 页", "text": "分工受市场范围限制" }]);
        store::add_message(&c, &uid, store::ASSISTANT, &reply("因为分工靠交换 [1]。\n\n市场小就分不细。", cite), NOW).unwrap();
        let rel = write(&c, &s, &uid).unwrap();
        assert_eq!(rel, format!("Chats/Pith/2026-11-25 分工为什么受市场范围限制 {tail}.md"));
        let text = std::fs::read_to_string(s.abs(&rel).unwrap()).unwrap();
        assert!(text.starts_with(&format!("---\nid: \"{uid}\"\nclient: \"pith\"\nmodel: \"deepseek-flash\"\ncreated: \"{NOW}\"\n")), "{text}");
        assert!(text.contains("title: \"分工为什么受市场范围限制\"\nsources: [\"P17\"]\nnotes: []\n---\n"));
        assert!(text.contains("\n## 你\n\n斯密怎么说？\n\n## Pith\n\n因为分工靠交换 [1]。\n\n市场小就分不细。\n"), "{text}");
        assert!(text.ends_with("\n## 出处\n\n[1] 《国富论》 斯密 第 1 篇第 3 章 · 第 17 页\n"), "{text}");
        assert!(!text.contains("工具过程"), "工具过程不写");

        // 再答一回：还是那一份
        store::add_message(&c, &uid, "you", &json!({ "text": "网上怎么说？" }), NOW).unwrap();
        let web = json!([
            { "n": 2, "handle": "W45", "kind": "网页", "src": "示例市统计公报", "loc": "example.org · 取于 2026-11-25", "url": "https://example.org/a" },
            { "n": 1, "handle": "P17" }
        ]);
        let mut answer = reply("公报里也这么写 [2]。", web);
        std::fs::create_dir_all(s.notes()).unwrap();
        std::fs::write(s.notes().join("改过名的笔记.md"), "---\nid: n-20261125-0001\n---\n正文").unwrap();
        std::fs::write(s.notes().join("子代理笔记.md"), "---\nid: n-20261125-0004\n---\n正文").unwrap();
        std::fs::write(s.notes().join("无关笔记.md"), "---\nid: n-20261125-0005\n---\n正文").unwrap();
        use crate::gateway::Role;
        let call = |id: &str, name: &str| Part::ToolCall { call_id: id.into(), name: name.into(), input: json!({}), signature: None };
        let result = |id: &str, text: &str, is_error| Part::ToolResult { call_id: id.into(), output: text.into(), is_error, loaded: Vec::new(), images: vec![] };
        answer["transcript"] = json!([
            Message { role: Role::Assistant, parts: vec![call("a", "pith_save_note"), call("b", "pith_save_note"), call("c", "pith_save_note"), call("d", "pith_read"), call("e", "delegate")] },
            Message { role: Role::User, parts: vec![
                result("a", "已存笔记 n-20261125-0001 · `Notes/一.md`", false),
                result("b", "站主确认了。已存笔记 n-20261125-0001 · `Notes/一.md`", false),
                result("c", "已存笔记 n-20261125-0002 · `Notes/二.md`", true),
                result("d", "已存笔记 n-20261125-0003 · `Notes/三.md`", false),
                result("e", &json!({
                    "摘要": "另提到了 n-20261125-0005",
                    "产出": ["n-20261125-0001 · Notes/一.md", "n-20261125-0004 · Notes/四.md", "n-20261125-0002 · Notes/已撤回.md", "n-20261125-0005 · Projects/文件.md"]
                }).to_string(), false),
            ] },
        ]);
        store::add_message(&c, &uid, store::ASSISTANT, &answer, NOW).unwrap();
        assert_eq!(write(&c, &s, &uid).unwrap(), rel);
        let text = std::fs::read_to_string(s.abs(&rel).unwrap()).unwrap();
        assert!(text.contains("sources: [\"P17\",\"W45\"]\nnotes: [\"n-20261125-0001\",\"n-20261125-0004\"]\n"));
        assert!(text.contains("[2] 「示例市统计公报」 example.org · 取于 2026-11-25 https://example.org/a\n"), "{text}");
        assert_eq!(files(&s).len(), 1);

        // 改标题：跟着改名，只有一份
        store::rename(&c, &uid, "市场范围").unwrap();
        let renamed = write(&c, &s, &uid).unwrap();
        assert_eq!(renamed, format!("Chats/Pith/2026-11-25 市场范围 {tail}.md"));
        assert_eq!(files(&s), [format!("2026-11-25 市场范围 {tail}.md")]);

        // 重答：写的是看着的这一支；换回去照那一支重写
        store::add_variant(&c, &uid, 3, "换个问法：网上的说法？", &json!({ "text": "换个问法：网上的说法？" }), NOW).unwrap();
        store::add_message(&c, &uid, store::ASSISTANT, &reply("另一支的回答。", json!([])), NOW).unwrap();
        write(&c, &s, &uid).unwrap();
        let text = std::fs::read_to_string(s.abs(&renamed).unwrap()).unwrap();
        assert!(text.contains("换个问法") && text.contains("另一支的回答。") && !text.contains("公报里也这么写"), "{text}");
        assert!(text.contains("sources: [\"P17\"]\nnotes: []\n"));
        store::show_variant(&c, &uid, 3).unwrap();
        write(&c, &s, &uid).unwrap();
        let text = std::fs::read_to_string(s.abs(&renamed).unwrap()).unwrap();
        assert!(text.contains("公报里也这么写") && !text.contains("另一支的回答。"), "{text}");
        assert_eq!(files(&s).len(), 1);

        // 撤销新建后文件消失，历史结果照留，重写时两个编号都拿掉。
        std::fs::remove_file(s.notes().join("改过名的笔记.md")).unwrap();
        std::fs::remove_file(s.notes().join("子代理笔记.md")).unwrap();
        write(&c, &s, &uid).unwrap();
        let text = std::fs::read_to_string(s.abs(&renamed).unwrap()).unwrap();
        assert!(text.contains("sources: [\"P17\",\"W45\"]\nnotes: []\n"));

        // 站主把文件挪走了：照现在的名字新写一份
        std::fs::remove_file(s.abs(&renamed).unwrap()).unwrap();
        assert_eq!(write(&c, &s, &uid).unwrap(), renamed);

        // 删对话：文件留着
        store::delete(&c, &uid).unwrap();
        assert!(s.abs(&renamed).unwrap().is_file());
    }

    #[test]
    fn undoing_a_delegated_note_rewrites_the_export() {
        use crate::chat::run::Runs;
        use crate::gateway::Role;
        use crate::harness::perms::Row;
        use std::time::{Duration, Instant};
        use tauri::Manager;

        let dir = temp_dir("chat-export-undo");
        let app = tauri::test::mock_builder().build(tauri::test::mock_context(tauri::test::noop_assets())).unwrap();
        app.manage(crate::AppState::init(crate::paths::DataPaths::new(dir.join("data"))));
        app.manage(Runs::default());
        let state = app.state::<crate::AppState>();
        let studio = state.studio();
        let saved = crate::notes::store(&state.paths.root, &studio, crate::notes::Edit::Save(None),
            "---\nclaim: 抽样\nconfidence: 高\n---\n## 结论\n## 依据\n", "pith", "qwen4-max", &state.local()).unwrap();
        let mut body = reply("子代理存了一条笔记。", json!([]));
        body["transcript"] = json!([
            Message { role: Role::Assistant, parts: vec![Part::ToolCall { call_id: "child".into(), name: "delegate".into(), input: json!({}), signature: None }] },
            Message { role: Role::User, parts: vec![Part::ToolResult { call_id: "child".into(),
                output: json!({"产出": [format!("{} · {}", saved.id, saved.path)]}).to_string(), is_error: false, loaded: Vec::new(), images: vec![] }] },
        ]);
        body["changes"] = json!([Row { id: "change-1".into(), tool: "pith_save_note".into(), undoable: true,
            undo: json!({"kind": "studio", "entry": saved.log_id}), ..Default::default() }]);
        let (uid, rel) = {
            let _guard = crate::notes::WriteGuard::take(&studio).unwrap();
            state.with_db(|c| {
                let uid = store::create(c, "抽样", NOW)?;
                store::add_message(c, &uid, store::ASSISTANT, &body, NOW)?;
                let rel = write(c, &studio, &uid)?;
                Ok((uid, rel))
            }).unwrap()
        };
        let path = studio.abs(&rel).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains(&format!("notes: [\"{}\"]", saved.id)));
        super::super::perms::chat_change_undo(app.handle().clone(), state, app.state(), uid, "change-1".into()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !std::fs::read_to_string(&path).unwrap().contains("\nnotes: []\n") {
            assert!(Instant::now() < deadline, "撤销后没有重写对话导出");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    /// 对峙 Hook（3.4.0 第 4 期）：`[结论]` 记号不进导出；反方意见跟在那条回答后面，一轮一节
    #[test]
    fn conclusion_marks_stay_out_and_rebuttals_follow_the_answer() {
        let c = memory_db();
        let dir = temp_dir("chat-export-confront");
        let s = Studio::new(dir.join("Studio"));
        let uid = store::create(&c, "选哪个", NOW).unwrap();
        store::add_message(&c, &uid, "you", &json!({ "text": "A 和 B 选哪个？" }), NOW).unwrap();
        let mut body = reply("[结论]\n推荐 A [1]。", json!([{ "n": 1, "handle": "P17", "src": "《国富论》", "loc": "第 17 页" }]));
        body["rebuttals"] = json!([
            { "round": 1, "model": "neon", "label": "", "text": "样本太小 [1]。" },
            { "round": 2, "model": "neon", "label": "Neon", "text": "照旧成立。" },
        ]);
        store::add_message(&c, &uid, store::ASSISTANT, &body, NOW).unwrap();
        let text = render(&store::get(&c, &uid).unwrap(), &s).unwrap();
        assert!(!text.contains("结论]"), "{text}");
        assert!(text.contains("\n## Pith\n\n推荐 A [1]。\n\n### 反方 · auditor · neon · 第 1 轮\n\n样本太小 [1]。\n\n### 反方 · auditor · Neon · 第 2 轮\n\n照旧成立。\n"), "{text}");
    }

    /// 正文空、只有反方（auditor 交回后就停了）：这条回答照样写，反方和它的出处都在；正文和反方都空的才跳过
    #[test]
    fn a_reply_with_only_rebuttals_is_still_written() {
        let c = memory_db();
        let dir = temp_dir("chat-export-rebuttal-only");
        let s = Studio::new(dir.join("Studio"));
        let uid = store::create(&c, "选哪个", NOW).unwrap();
        store::add_message(&c, &uid, "you", &json!({ "text": "A 和 B 选哪个？" }), NOW).unwrap();
        let mut body = reply("", json!([{ "n": 1, "handle": "P17", "src": "《国富论》", "loc": "第 17 页" }]));
        body["paragraphs"] = json!([]);
        body["ending"] = json!("stopped");
        body["rebuttals"] = json!([{ "round": 1, "model": "neon", "label": "Neon", "text": "样本太小 [1]。" }]);
        store::add_message(&c, &uid, store::ASSISTANT, &body, NOW).unwrap();
        store::add_message(&c, &uid, "you", &json!({ "text": "那 B 呢？" }), NOW).unwrap();
        let mut empty = reply("", json!([]));
        empty["paragraphs"] = json!([]);
        store::add_message(&c, &uid, store::ASSISTANT, &empty, NOW).unwrap();
        let text = render(&store::get(&c, &uid).unwrap(), &s).unwrap();
        assert!(text.contains("\n## 你\n\nA 和 B 选哪个？\n\n## Pith\n\n### 反方 · auditor · Neon\n\n样本太小 [1]。\n\n## 你\n\n那 B 呢？\n"), "{text}");
        assert_eq!(text.matches("## Pith").count(), 1, "两样都空的那条跳过：{text}");
        assert!(text.ends_with("\n## 出处\n\n[1] 《国富论》 第 17 页\n"), "{text}");
    }
}
