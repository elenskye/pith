//! 外部客户端的调用日志：谁、从哪来、哪个工具、成没成、为什么、多久。客户端说「没得到确认」时，
//! 看这里就知道请求到没到 Pith。不记参数、结果和令牌；原因里的笔记标题、题目原文也不记。
//! 几个进程（App、各家起的 `--mcp`）写同一份，靠 `.lock` 排队。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::Instant;

use serde_json::{Map, Value, json};

use super::{Client, Origin};
use crate::text::now_iso;

/// 满了挪成 `.old`，只留这两份
const MAX: u64 = 8 << 20;
const REASON: usize = 300;

/// 两份分开：公网上乱撞的请求不挤掉真调用
#[derive(Clone, Copy)]
pub(super) enum Log {
    Calls,
    Refused,
}

fn append(root: &Path, log: Log, row: Value) {
    let name = match log {
        Log::Calls => "mcp",
        Log::Refused => "mcp-refused",
    };
    let dir = root.join("logs");
    let path = dir.join(format!("{name}.jsonl"));
    let done = fs::create_dir_all(&dir).and_then(|()| {
        // 换文件和追加要一起锁住，不然两个进程同时换会盖掉旧的那份
        let lock = OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(".lock"))?;
        lock.lock()?;
        if fs::metadata(&path).is_ok_and(|m| m.len() >= MAX) {
            fs::rename(&path, dir.join(format!("{name}.old.jsonl")))?;
        }
        OpenOptions::new().create(true).append(true).open(&path)?.write_all(format!("{row}\n").as_bytes())
    });
    if let Err(e) = done {
        eprintln!("调用日志写不了：{e}");
    }
}

fn row(client: &Client, origin: Origin) -> Map<String, Value> {
    let json = json!({ "at": now_iso(), "pid": std::process::id(), "client": client.name, "family": client.family.slug(), "from": origin.slug() });
    let Value::Object(mut row) = json else { unreachable!() };
    if let Some(by) = client.by {
        row.insert("by".into(), by.slug().into());
    }
    row
}

/// 连上、断开、回话送不出去
pub(super) fn event(root: &Path, client: &Client, origin: Origin, what: &str, reason: Option<&str>) {
    let mut row = row(client, origin);
    row.insert("event".into(), what.into());
    if let Some(reason) = reason {
        row.insert("reason".into(), short(reason).into());
    }
    append(root, Log::Calls, row.into());
}

/// 一次工具调用。`result` 是交给客户端的那份；客户端取消了的另标 `cancelled`，`ok` 照实（办完了才收到取消的是 true）
pub(super) fn call(root: &Path, client: &Client, origin: Origin, tool: &str, since: Instant, result: &Result<Value, (i32, String)>, cancelled: bool) {
    let reason = match result {
        // 撞上别人改动的，文字里列着改了哪几行：那是内容，只记原因
        Ok(result) if result["isError"] == true && result["structuredContent"]["kind"] == "conflict" => result["structuredContent"]["message"].as_str().unwrap_or("conflict"),
        Ok(result) if result["isError"] == true => result["content"][0]["text"].as_str().unwrap_or("出错"),
        Ok(_) => "",
        Err((_, message)) => message,
    };
    let reason = quiet(reason);
    let mut row = row(client, origin);
    row.insert("tool".into(), short(tool).into());
    row.insert("ok".into(), reason.is_empty().into());
    if cancelled {
        row.insert("cancelled".into(), true.into());
    }
    if !reason.is_empty() {
        row.insert("reason".into(), short(&reason).into());
    }
    row.insert("ms".into(), (since.elapsed().as_millis() as u64).into());
    append(root, Log::Calls, row.into());
}

/// 云端办完了，回话送不出去
pub(super) fn lost(root: &Path, rpc: &str, reason: &str) {
    append(root, Log::Calls, json!({ "at": now_iso(), "pid": std::process::id(), "from": "cloud", "event": "reply_lost", "reason": short(&format!("{rpc}：{reason}")) }));
}

/// 云端入口没放进来的一次请求
pub(super) fn refused(root: &Path, method: &str, path: &str, status: u16, token: bool) {
    append(root, Log::Refused, json!({ "at": now_iso(), "method": short(method), "path": short(path), "status": status, "token": token }));
}

/// 去掉原因里的内容：最像的几份的标题、问卷的题目
fn quiet(reason: &str) -> String {
    if let Some((before, rest)) = reason.split_once(super::studio::NEAR) {
        return format!("{before}（最像的几份没列）{}", rest.rsplit('\n').next().unwrap_or_default());
    }
    match reason.split_once('\n') {
        Some((first, hint)) => format!("{}\n{hint}", crate::notes::form::untitled(first)),
        None => crate::notes::form::untitled(reason),
    }
}

fn short(text: &str) -> String {
    text.chars().take(REASON).collect::<String>().replace('\n', " ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::temp_dir;

    #[test]
    fn full_log_moves_aside_and_long_reasons_are_cut() {
        let dir = temp_dir("mcp-log");
        let client = Client::new("codex-mcp-client");
        let failed = Ok(json!({ "isError": true, "content": [{ "type": "text", "text": "长\n".repeat(REASON) }] }));
        call(&dir, &client, Origin::Local, "pith_save_note", Instant::now(), &failed, false);
        let path = dir.join("logs/mcp.jsonl");
        let first: Value = serde_json::from_str(fs::read_to_string(&path).unwrap().trim()).unwrap();
        assert_eq!((&first["family"], &first["from"], &first["ok"]), (&json!("chatgpt"), &json!("local"), &json!(false)));
        assert_eq!(first["by"], "name");
        assert_eq!(first["reason"].as_str().unwrap().chars().count(), REASON);
        let file = OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(2 << 20).unwrap();
        event(&dir, &client, Origin::Cloud, "connected", None);
        assert!(!dir.join("logs/mcp.old.jsonl").exists());
        file.set_len(8 << 20).unwrap();
        event(&dir, &client, Origin::Cloud, "connected", None);
        assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 1);
        assert!(dir.join("logs/mcp.old.jsonl").exists());
    }
}
