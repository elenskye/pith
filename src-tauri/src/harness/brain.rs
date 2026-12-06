//! 开发版的模拟模型的「脑子」：不联网、不花钱，照真模型的样子走一遍循环——先查（问题里有算式先算，再查知识库、文献库）、
//! 再做一张交付卡、最后写回答，回答里引用知识库找到的前两段（`[P123]`，程序换成 [1]），说清楚这是模拟的。
//! 站主用了 `/init`（2.0.0 第 2 期）：先一张 ASK 卡问类型（第 5 期起两题、带预览，答了同一回接着做），答了调 `project_init`（默认位置、短名带时刻），再说一句起好了。
//! `/handoff`（第 3 期）：读 `HANDOFF.md` → `handoff_write`（原样加一行）→ 说一句；`/takeover`：`takeover_read` → 每条「看不出（模拟）」。
//! 项目里说「写个脚本……」（第 6 期）：看 `data/` → `write_file` 写 `merge.sh`（把 data/ 里的 CSV 合成 `merged.csv`）→ `bash_run` 跑一遍 → 说一句；
//! 说「撤销……」：`undo_round` → 说一句。
//! 编码项目里说「小工具」「分头」（第 7 期）：一批派两个「工」（各划一个文件）→ 跑测试 → 派「审」→ 自己 `git commit` → 说一句；
//! 「工」照划给它的第一块写文件，「审」看改动交「结论：通过」。
//! 项目里说「做个网页」（第 8 期）：写 `index.html` → `bash_background` 留着起一个本机的 `http.server` → `page_screenshot`
//! 截一张（模型看不了图就跳过）→ 预览的交付卡（`page`）→ 说一句；说「停掉」：`list` → 一个个 `stop`。
//! 后台的活（第 13 期）：说「后台读一下……」「后台查一下……」「去搜一下……」→ `delegate background=true`（一句里几样都有就派几件）→
//! 说一句派出去了；「查」：`kb_search` → `library_search` → 报告；「搜」：`web_search` → `web_fetch` 第一条 → 报告（搜不了就把那一句写进报告）；
//! 「读」：`kb_search` → 报告；任务卡回来、主角色自己接的那一回：说一句收到了，引卡里的头两个编号；「审」核草稿：数一数账上的原文，交「结论：通过」。
//! 「把这几篇打上『就业』放进新集合」（第 14 期）：翻文献库取头三条 → `library_tag` → `library_collect`（集合名就是那个标签）→ 说一句；
//! 照站主设的权限，直接做的回答里留一行，要问的出改库卡。
//! 话里有「补全」（第 17 期）：`library_complete`（不写条目号 = 最近入库的那一批）→ 说一句。
//! 正式版、`PITH_REAL_MODEL=1` 用不到它。

use serde_json::json;

use crate::gateway::mock::{Brain, Turn};
use crate::gateway::{Message, Part, Request, Role};

/// 这一问（最后一条带文字的站主消息；去掉开头那一行上下文）
fn question(req: &Request) -> String {
    let text = req.messages.iter().rev().filter(|m| m.role == Role::User).map(Message::text).find(|t| !t.trim().is_empty()).unwrap_or_default();
    text.split_once("\n\n").map(|(_, q)| q.to_string()).unwrap_or(text).trim().to_string()
}

/// 这一问以后已经调过哪些工具、拿到什么
fn since_question(req: &Request) -> Vec<(String, String)> {
    let start = req.messages.iter().rposition(|m| m.role == Role::User && !m.text().trim().is_empty()).unwrap_or(0);
    let mut names = std::collections::HashMap::new();
    let mut out = Vec::new();
    for m in &req.messages[start..] {
        for p in &m.parts {
            match p {
                Part::ToolCall { call_id, name, .. } => {
                    names.insert(call_id.clone(), name.clone());
                }
                Part::ToolResult { call_id, output, .. } => out.push((names.get(call_id).cloned().unwrap_or_default(), output.clone())),
                _ => {}
            }
        }
    }
    out
}

fn arithmetic(q: &str) -> Option<String> {
    let expr: String = q.chars().filter(|c| c.is_ascii_digit() || "+-*/().% ×÷".contains(*c)).collect();
    let expr = expr.trim().to_string();
    (expr.chars().any(|c| c.is_ascii_digit()) && expr.chars().any(|c| "+-*/×÷".contains(c))).then_some(expr)
}

/// `/init` 那一句前面的指示（`project::context::command_note`）
const INIT_MARK: &str = "站主用了 /init：要起一个项目";
const INIT_KINDS: [(&str, &str); 3] = [("code", "Code"), ("work", "Work"), ("research", "Research")];

/// `/init`：这一句带着指示 → 问题卡；上一句带着、这一句是回答 → project_init；调过了 → 说一句
fn init_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    if !req.tools.iter().any(|t| t.name == "project_init") {
        return None;
    }
    let users: Vec<String> = req.messages.iter().filter(|m| m.role == Role::User).map(Message::text).filter(|t| !t.trim().is_empty()).collect();
    let last = users.last()?;
    if let Some((_, out)) = done.iter().find(|(n, _)| n == "project_init") {
        return Some(Turn::text(format!("（模拟）{out}\n\n以后在左栏这个项目的组里开新对话，就是在这个项目里问。")));
    }
    // 问过了：站主的回答作为 ask_user 的结果回来（2.0.0 第 5 期起同一回接着写）；旧的路子是下一句话
    let answered = done.iter().find(|(n, _)| n == "ask_user").map(|(_, out)| out.clone());
    if last.contains(INIT_MARK) && answered.is_none() {
        let options: Vec<serde_json::Value> = INIT_KINDS.iter().enumerate().map(|(i, (_, name))| json!({ "label": format!("{name} 项目「演示」{}", if i == 0 { "（推荐）" } else { "" }), "description": "放在默认位置，英文短名带上现在的时刻" })).collect();
        return Some(Turn {
            text: "起项目之前先定几件事。".into(),
            calls: vec![("ask_user".into(), json!({ "questions": [
                { "question": "起一个什么样的项目？（模拟：名字是「演示」）", "header": "类型", "multiSelect": false, "options": options },
                { "question": "要不要先放一份 README？（模拟，不影响结果）", "header": "README", "multiSelect": false, "options": [
                    { "label": "要（推荐）", "description": "写一段说明", "preview": "# 演示\n\n- 类型：Code\n- 位置：默认" },
                    { "label": "不要", "description": "只摆骨架" }
                ] }
            ] }))],
            ..Default::default()
        });
    }
    let last = match &answered {
        Some(a) if a.contains("跳过") => return Some(Turn::text("（模拟）好，你直接说要起什么样的项目。")),
        Some(a) => a.clone(),
        None if users.len() >= 2 && users[users.len() - 2].contains(INIT_MARK) => last.clone(),
        None => return None,
    };
    let kind = INIT_KINDS.iter().find(|(_, name)| last.contains(name)).map(|(id, _)| *id).unwrap_or("work");
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() % 100_000).unwrap_or(0);
    Some(Turn::call("project_init", json!({ "name": "演示", "slug": format!("demo-{kind}-{stamp}"), "kind": kind })))
}

/// `/handoff`、`/takeover` 那一句前面的指示（`project::context::command_note`）
const HANDOFF_MARK: &str = "站主用了 /handoff：";
const TAKEOVER_MARK: &str = "站主用了 /takeover：";
const OUTSIDE_MARK: &str = "但这段对话不在项目里";
const ORGANIZE_MARK: &str = "站主用了 /organize：";

/// read_file 的结果去掉行号和末尾的分页提示 → 原文
fn unnumbered(read: &str) -> String {
    read.lines().filter_map(|l| l.split_once('\t').filter(|(n, _)| n.trim().chars().all(|c| c.is_ascii_digit()) && !n.trim().is_empty()).map(|(_, t)| t)).collect::<Vec<_>>().join("\n")
}

fn handoff_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    let last = req.messages.iter().rev().filter(|m| m.role == Role::User).map(Message::text).find(|t| !t.trim().is_empty())?;
    if (last.contains("站主用了 /handoff") || last.contains("站主用了 /takeover")) && last.contains(OUTSIDE_MARK) {
        return Some(Turn::text("（模拟）这段对话不在项目里，交接要在项目里做。打 /init 起一个项目，或者把已有的文件夹挂成项目，再在那个项目里交。"));
    }
    if last.contains("站主用了 /organize") && last.contains(OUTSIDE_MARK) {
        return Some(Turn::text("（模拟）暂存箱在项目文件夹里（inbox/），到项目的对话里再打 /organize。"));
    }
    if last.contains(ORGANIZE_MARK) && req.tools.iter().any(|t| t.name == "inbox_plant") {
        return Some(organize_turn(done));
    }
    let got = |name: &str| done.iter().find(|(n, _)| n == name).map(|(_, r)| r.clone());
    if last.contains(HANDOFF_MARK) && req.tools.iter().any(|t| t.name == "handoff_write") {
        if let Some(out) = got("handoff_write") {
            return Some(Turn::text(match out.split_once('：') {
                Some((head, _)) if out.starts_with("交接单") => format!("（模拟）{head}。在 Claude Code 里打开项目的文件夹，让它照这张单子做；做完回来打 /takeover。"),
                _ => format!("（模拟）没交成：{out}"),
            }));
        }
        let Some(read) = got("read_file") else {
            return Some(Turn { text: "我先看看现在的 HANDOFF.md。".into(), calls: vec![("read_file".into(), json!({ "path": "HANDOFF.md" }))], ..Default::default() });
        };
        let q = question(req);
        let title: String = if q.is_empty() { "模拟的交接".into() } else { q.chars().filter(|c| !"？?。！!".contains(*c)).take(24).collect() };
        let now = unnumbered(&read);
        let handoff = if now.is_empty() { String::new() } else { format!("{}\n\n- 交出去了：{title}（模拟）。\n", now.trim_end()) };
        return Some(Turn::call(
            "handoff_write",
            json!({
                "title": title,
                "goal": format!("（模拟）{}", if q.is_empty() { "照这段对话谈定的做" } else { &q }),
                "inputs": ["HANDOFF.md"],
                "deliverables": ["改好的文件", "REPORT.md"],
                "done": ["改动提交了（用 Git 的项目）", "REPORT.md 写了每一条做到没有"],
                "constraints": ["只改这件事要改的文件"],
                "handoff": handoff,
            }),
        ));
    }
    if last.contains(TAKEOVER_MARK) && req.tools.iter().any(|t| t.name == "takeover_read") {
        let Some(out) = got("takeover_read") else {
            return Some(Turn::call("takeover_read", json!({})));
        };
        if !out.starts_with("# 交接单") {
            return Some(Turn::text(format!("（模拟）没接回来：{out}")));
        }
        // 交接单原文里「怎样算做完」那几条
        let items: Vec<String> = out.split("## 怎样算做完").nth(1).unwrap_or("").lines().map(str::trim).take_while(|l| !l.starts_with("##")).filter(|l| l.chars().next().is_some_and(|c| c.is_ascii_digit())).map(|l| format!("{l} —— 看不出（模拟：没有真的去对照）")).collect();
        let head = out.lines().next().unwrap_or("").trim_start_matches("# ").to_string();
        return Some(Turn::text(format!("（模拟）{head}。\n\n{}\n\n下一步：照 HANDOFF.md 接着做。", if items.is_empty() { "交接单里没写「怎样算做完」。".to_string() } else { items.join("\n") })));
    }
    None
}

/// /organize：先列，再一份一份种（来源或名字里带着项目引用的库名就进那个库，别的进「暂存箱」），种完说几份进了哪
fn organize_turn(done: &[(String, String)]) -> Turn {
    let Some(list) = done.iter().find(|(n, _)| n == "inbox_list").map(|(_, r)| r.clone()) else {
        return Turn { text: "我先看看暂存箱里有什么。".into(), calls: vec![("inbox_list".into(), json!({}))], ..Default::default() };
    };
    let planted: Vec<&String> = done.iter().filter(|(n, _)| n == "inbox_plant").map(|(_, r)| r).collect();
    // 能种进的库：「项目引用的 「a」「b」；」那一段
    let mine: Vec<String> = list.split("项目引用的 ").nth(1).and_then(|t| t.split('；').next()).map(|t| t.split('「').filter_map(|x| x.split_once('」').map(|(n, _)| n.to_string())).collect()).unwrap_or_default();
    let files: Vec<(String, String)> = list
        .lines()
        .filter_map(|l| l.strip_prefix("- "))
        .filter(|l| !l.contains("Pith 收不了"))
        .filter_map(|l| l.split(" · ").next().map(|n| (n.to_string(), l.to_string())))
        .collect();
    let tried = planted.len();
    if let Some((name, line)) = files.get(tried) {
        let kb = mine.iter().find(|k| line.contains(k.as_str())).cloned().unwrap_or_else(|| crate::kb::store::INBOX.to_string());
        return Turn::call("inbox_plant", json!({ "name": name, "kb": kb }));
    }
    if files.is_empty() {
        return Turn::text("（模拟）暂存箱里没有能种的文件。");
    }
    let lines: Vec<String> = planted.iter().map(|r| format!("- {}", r.lines().next().unwrap_or(""))).collect();
    Turn::text(format!("（模拟）整理完了，{} 份：\n{}", lines.len(), lines.join("\n")))
}

/// 模拟写的脚本：data/ 里的 CSV 合成 merged.csv，表头只留一份
pub const MERGE_SCRIPT: &str = "#!/bin/sh\n# 模拟：把 data/ 里的 CSV 合成 merged.csv（表头只留第一份的）\nset -e\nout=merged.csv\n: > \"$out\"\nfirst=1\nfor f in data/*.csv; do\n  [ -e \"$f\" ] || continue\n  if [ \"$first\" = 1 ]; then cat \"$f\" >> \"$out\"; first=0; else tail -n +2 \"$f\" >> \"$out\"; fi\ndone\necho \"合并了 $(ls data/*.csv 2>/dev/null | wc -l | tr -d ' ') 张表，$(wc -l < \"$out\" | tr -d ' ') 行\"\n";

/// 项目里改文件、跑命令、撤销（第 6 期）
fn work_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    let q = question(req);
    let can = |name: &str| req.tools.iter().any(|t| t.name == name);
    let got = |name: &str| {
        done.iter()
            .rev()
            .find(|(n, _)| n == name)
            .map(|(_, r)| r.clone())
    };
    if q.contains("撤销") && can("undo_round") {
        return Some(match got("undo_round") {
            None => Turn::call("undo_round", json!({})),
            Some(r) => Turn::text(format!("（模拟）{r}")),
        });
    }
    if !(q.contains("脚本") && can("bash_run") && can("write_file")) {
        return None;
    }
    if got("list_directory").is_none() {
        return Some(Turn {
            text: "我先看看 data/ 里有什么。".into(),
            calls: vec![("list_directory".into(), json!({ "path": "data" }))],
            ..Default::default()
        });
    }
    if got("write_file").is_none() {
        return Some(Turn {
            text: "写一个合并的脚本。".into(),
            calls: vec![(
                "write_file".into(),
                json!({ "path": "merge.sh", "content": MERGE_SCRIPT }),
            )],
            ..Default::default()
        });
    }
    let Some(ran) = got("bash_run") else {
        return Some(Turn::call("bash_run", json!({ "command": "sh merge.sh" })));
    };
    let last = ran
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
        .to_string();
    Some(Turn::text(format!(
        "（模拟）写了 merge.sh，跑了一遍：{last}。结果在 merged.csv；回答下面点「撤销」能回到写之前。"
    )))
}

/// 模拟做的网页
pub const PAGE_HTML: &str = "<!doctype html>\n<meta charset=\"utf-8\">\n<title>演示</title>\n<body style=\"font-family: -apple-system; padding: 48px\">\n<h1>（模拟）一个小网页</h1>\n<p>Pith 在预览窗里打开它。</p>\n</body>\n";

/// 项目里做网页、看、交出预览；停掉后台命令（第 8 期）
fn page_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    let q = question(req);
    let can = |name: &str| req.tools.iter().any(|t| t.name == name);
    let got = |name: &str| done.iter().rev().find(|(n, _)| n == name).map(|(_, r)| r.clone());
    if !can("bash_background") {
        return None;
    }
    if q.contains("停掉") {
        let Some(list) = got("bash_background") else {
            return Some(Turn::call("bash_background", json!({ "action": "list" })));
        };
        if done.iter().filter(|(n, _)| n == "bash_background").count() == 1 {
            let ids: Vec<String> = list
                .lines()
                .filter(|l| l.contains("在跑"))
                .filter_map(|l| l.split_once("id ").map(|(_, r)| r.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect()))
                .collect();
            let calls: Vec<(String, serde_json::Value)> = ids.into_iter().map(|id| ("bash_background".to_string(), json!({ "action": "stop", "id": id }))).collect();
            if !calls.is_empty() {
                return Some(Turn { text: "停掉在跑的。".into(), calls, ..Default::default() });
            }
        }
        return Some(Turn::text("（模拟）在跑的后台命令都停了。"));
    }
    if !(q.contains("网页") && can("write_file")) {
        return None;
    }
    if got("write_file").is_none() {
        return Some(Turn { text: "先写一页。".into(), calls: vec![("write_file".into(), json!({ "path": "index.html", "content": PAGE_HTML }))], ..Default::default() });
    }
    let Some(started) = got("bash_background") else {
        return Some(Turn::call("bash_background", json!({ "action": "start", "name": "dev", "keep": true, "command": "python3 -m http.server 0 --bind 127.0.0.1" })));
    };
    let Some(url) = crate::project::background::local_url(&started) else {
        return Some(Turn::text(format!("（模拟）dev server 没给出地址：{}", started.lines().next().unwrap_or(""))));
    };
    if can("page_screenshot") && got("page_screenshot").is_none() {
        return Some(Turn::call("page_screenshot", json!({ "url": url, "width": 800, "height": 500 })));
    }
    if got("deliver").is_none() {
        return Some(Turn::call("deliver", json!({ "kind": "page", "title": "（模拟）一个小网页", "summary": "index.html，本机的 dev server 留着", "url": url })));
    }
    Some(Turn::text(format!("（模拟）做了 index.html，dev server 留在 {url}；点下面的卡在预览窗里看。不要了就说「停掉」，或者点对话顶上的停。")))
}

/// 模拟的「工」写的：数一段话有几个词
pub const COUNT_PY: &str = "\"\"\"（模拟）数一段话有几个词。\"\"\"\n\n\ndef count(text):\n    return len(text.split())\n";
/// 模拟的「工」写的测试：直接跑
pub const TEST_PY: &str = "import os\nimport sys\n\nsys.path.insert(0, os.path.join(os.path.dirname(__file__), \"..\", \"tools\"))\nfrom count import count\n\nassert count(\"a b  c\") == 3\nassert count(\"\") == 0\nprint(\"2 个测试都过了\")\n";

/// 最后一条站主消息（整条：「工」「审」的任务写在后半）
fn last_ask(req: &Request) -> String {
    req.messages.iter().rev().filter(|m| m.role == Role::User).map(Message::text).find(|t| !t.trim().is_empty()).unwrap_or_default()
}

/// 编码项目里分给「工」、派「审」、自己提交（第 7 期）
fn crew_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    let can = |name: &str| req.tools.iter().any(|t| t.name == name);
    let got = |name: &str| done.iter().rev().find(|(n, _)| n == name).map(|(_, r)| r.clone());
    let ask = last_ask(req);
    // 「工」：写划给它的第一块
    if let Some((_, list)) = ask.split_once("你能改的（别处改不了）：") {
        let path = list.lines().find_map(|l| l.trim().strip_prefix("- ")).unwrap_or("").trim().to_string();
        if let Some(r) = got("write_file") {
            return Some(Turn::text(format!("（模拟）{r}。只动了 {path}。")));
        }
        if path.is_empty() || !can("write_file") {
            return Some(Turn::text("（模拟）没划到能改的文件。"));
        }
        let content = if path.ends_with("test_count.py") { TEST_PY } else if path.ends_with(".py") { COUNT_PY } else { "（模拟）\n" };
        return Some(Turn::call("write_file", json!({ "path": path, "content": content })));
    }
    // 「审」：数一数改了几个文件，交结论
    if ask.contains("这一回到现在的改动：") && ask.contains("```diff") {
        let files = ask.matches("diff --git").count();
        return Some(Turn::text(format!("（模拟）看了这一回改的 {files} 个文件，没看出要紧的毛病。\n\n结论：通过")));
    }
    let q = question(req);
    if !((q.contains("小工具") || q.contains("分头")) && can("delegate") && can("bash_run")) {
        return None;
    }
    let delegated = done.iter().filter(|(n, _)| n == "delegate").count();
    let ran = done.iter().filter(|(n, _)| n == "bash_run").count();
    if delegated == 0 {
        return Some(Turn {
            text: "分给两个「工」：一个写工具，一个写测试。".into(),
            calls: vec![
                ("delegate".into(), json!({ "kind": "work", "title": "写数词的工具", "task": "在 tools/count.py 写 count(text)：数一段话有几个词。", "paths": ["tools/count.py"] })),
                ("delegate".into(), json!({ "kind": "work", "title": "写测试", "task": "在 tests/test_count.py 写测试，python3 直接跑。", "paths": ["tests/test_count.py"] })),
            ],
            ..Default::default()
        });
    }
    if ran == 0 {
        return Some(Turn::call("bash_run", json!({ "command": "python3 -B tests/test_count.py" })));
    }
    if delegated < 3 {
        return Some(Turn::call("delegate", json!({ "kind": "review", "title": "审这一回", "task": "看这一回的改动，挑要紧的毛病。" })));
    }
    if ran < 2 {
        return Some(Turn::call("bash_run", json!({ "command": "git add -A && git commit -q -m \"加一个数词的小工具\"" })));
    }
    // 「审」的报告（去掉「交回的报告」那一行）
    let review = got("delegate").unwrap_or_default();
    let said: Vec<&str> = review.lines().skip(1).map(str::trim).filter(|l| !l.is_empty()).map(|l| l.trim_start_matches("（模拟）")).collect();
    Some(Turn::text(format!("（模拟）两个「工」写了 tools/count.py 和 tests/test_count.py，测试跑过了；「审」说：{}；提交了。", said.join(" "))))
}

/// 站主说「清单」「分几步」「五步」（第 11 期）：列三项的清单，查知识库、查文献库、做交付卡，一项一项勾掉，最后全勾上再写回答
fn plan_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    let q = question(req);
    if !(["清单", "分几步", "五步", "一步步"].iter().any(|w| q.contains(w)) && req.tools.iter().any(|t| t.name == "update_plan")) {
        return None;
    }
    let has = |name: &str| done.iter().any(|(n, _)| n == name);
    let items = ["在知识库里找原文", "在文献库里找条目", "整理成一张交付卡"];
    let plan = |doing: usize| json!({ "items": items.iter().enumerate().map(|(i, c)| json!({ "content": c, "status": if i < doing { "completed" } else if i == doing { "in_progress" } else { "pending" } })).collect::<Vec<_>>() });
    let call = |doing: usize, name: &str, input: serde_json::Value| Turn { calls: vec![("update_plan".into(), plan(doing)), (name.into(), input)], ..Default::default() };
    let title: String = q.chars().take(24).collect();
    Some(if !has("kb_search") {
        Turn { text: "这件事分三步，我先列个清单。".into(), ..call(0, "kb_search", json!({ "query": q, "limit": 4 })) }
    } else if !has("library_search") {
        call(1, "library_search", json!({ "query": title }))
    } else if !has("deliver") {
        call(2, "deliver", json!({ "kind": "note", "title": title, "summary": "模拟的三步：找原文、找条目、整理。" }))
    } else if !done.iter().any(|(n, r)| n == "update_plan" && r.contains("都做完了")) {
        Turn::call("update_plan", plan(3))
    } else {
        let kb = done.iter().find(|(n, _)| n == "kb_search").map(|(_, r)| r.clone()).unwrap_or_default();
        let cited: Vec<String> = crate::kb::cite::handles(&kb).into_iter().take(1).map(|h| format!("[{h}]")).collect();
        Turn::text(format!("（模拟）三步都做完了：知识库里找到了原文{}，文献库查过，整理成了下面的交付卡。", cited.join("")))
    })
}

/// 站主 `@` 了以前的对话（第 11 期）：先 `conversation_read`，再说一句读到了什么
fn ref_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    let last = req.messages.iter().rev().filter(|m| m.role == Role::User).map(Message::text).find(|t| !t.trim().is_empty()).unwrap_or_default();
    let (_, rest) = last.split_once("uid: ")?;
    let uid: String = rest.chars().take_while(|c| !"）) ，、".contains(*c)).collect();
    if uid.is_empty() || !req.tools.iter().any(|t| t.name == "conversation_read") {
        return None;
    }
    Some(match done.iter().find(|(n, _)| n == "conversation_read") {
        None => Turn { text: "我先读一下你点名的那一段。".into(), calls: vec![("conversation_read".into(), json!({ "uid": uid }))], ..Default::default() },
        Some((_, r)) => {
            let first = r.lines().find(|l| l.starts_with("1. ")).map(|l| l.trim_start_matches("1. ").to_string()).unwrap_or_default();
            let cited: Vec<String> = crate::kb::cite::handles(r).into_iter().take(1).map(|h| format!("[{h}]")).collect();
            Turn::text(format!("（模拟）读了那一段：你当时问的是「{first}」{}。接着这个往下说。", if cited.is_empty() { String::new() } else { format!("，引过的原文还在 {}", cited.join("")) }))
        }
    })
}

/// 请别的角色说一条（第 12 期）：站主说「请编辑看看」→ `ask_role`，拿到它的话再接一句；
/// 被请来的那一个（系统提示里写着被请来）：照自己的名字说一条，不调工具
fn guest_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    if req.system.iter().any(|b| b.text.starts_with("你被请来")) {
        let me = req.system.iter().find_map(|b| b.text.split_once("现在由「").and_then(|(_, r)| r.split_once("」")).map(|(n, _)| n.to_string())).unwrap_or_default();
        let ask = req.messages.last().map(Message::text).unwrap_or_default();
        let q = ask.rsplit_once("请你说一条：").map(|(_, q)| q.trim().to_string()).unwrap_or_default();
        return Some(Turn::text(format!("（模拟）我是{me}。看了「{}」：最要紧的一处先改，别的不急。", q.chars().take(20).collect::<String>())));
    }
    if !req.tools.iter().any(|t| t.name == "ask_role") {
        return None;
    }
    let last = req.messages.iter().rev().filter(|m| m.role == Role::User).map(Message::text).find(|t| !t.trim().is_empty()).unwrap_or_default();
    // 「请编辑看看这段」「请审稿人、编辑都说说」：请到的名字照写的先后
    let (_, rest) = last.split_once("请")?;
    let wanted: Vec<String> = req.system.iter().filter_map(|b| b.text.split_once("请来说一条的角色")).flat_map(|(_, list)| list.lines().filter_map(|l| l.strip_prefix("- ")).map(|l| l.split_once("：").map_or(l, |(n, _)| n).to_string()).collect::<Vec<_>>()).filter(|n| rest.contains(n.as_str())).collect();
    let mut wanted = wanted;
    wanted.sort_by_key(|n| rest.find(n.as_str()));
    if wanted.is_empty() {
        return None;
    }
    let asked: Vec<&String> = done.iter().filter(|(n, _)| n == "ask_role").map(|(_, r)| r).collect();
    if let Some(next) = wanted.get(asked.len()).filter(|_| asked.len() < 3) {
        return Some(Turn { text: format!("我请{next}看看。"), calls: vec![("ask_role".into(), json!({ "role": next, "question": rest.trim() }))], ..Default::default() });
    }
    let said = if asked.iter().all(|r| r.contains("到上限")) { "请不到了" } else { "它们说的我都看了" };
    Some(Turn::text(format!("（模拟）{said}：我补一句，改之前先把原文对一遍。")))
}

/// 主对话里说「后台读一下」「后台查一下」「去搜一下」：派到后台（第 13 期）
fn background_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    let q = question(req);
    if !req.tools.iter().any(|t| t.name == "delegate") {
        return None;
    }
    let kinds: Vec<&str> = [("search", ["去搜", "后台搜"]), ("find", ["后台查", "去查"]), ("read", ["后台读", "去读"])].iter().filter(|(_, ws)| ws.iter().any(|w| q.contains(w))).map(|(k, _)| *k).collect();
    if kinds.is_empty() {
        return None;
    }
    let sent: Vec<&String> = done.iter().filter(|(n, _)| n == "delegate").map(|(_, r)| r).collect();
    if sent.is_empty() {
        let title: String = q.chars().filter(|c| !"？?。，,！!".contains(*c)).take(16).collect();
        let verb = |k: &str| match k {
            "search" => "搜",
            "find" => "查",
            _ => "读",
        };
        let calls = kinds.iter().map(|k| ("delegate".to_string(), json!({ "kind": k, "title": format!("{}：{title}", verb(k)), "task": q, "background": true }))).collect();
        return Some(Turn { text: "这件放到后台做。".into(), calls, ..Default::default() });
    }
    let said: Vec<String> = sent.iter().map(|r| r.lines().next().unwrap_or("").trim().to_string()).collect();
    Some(Turn::text(format!("（模拟）{}你可以接着问别的，做完会回到这段对话。", said.join(""))))
}

/// 派出去的「查」「搜」「读」那一边（第 13 期）
fn errand_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    let head = |p: &str| req.system.iter().any(|b| b.text.starts_with(p));
    let kind = if head("你是 Pith 派出去的「查」") {
        "find"
    } else if head("你是 Pith 派出去的「搜」") {
        "search"
    } else if head("你是 Pith 派出去的子代理") {
        "read"
    } else {
        return None;
    };
    let ask = last_ask(req);
    let task = ask.split_once("任务：").map(|(_, t)| t.lines().next().unwrap_or("").trim().to_string()).unwrap_or_default();
    let got = |name: &str| done.iter().find(|(n, _)| n == name).map(|(_, r)| r.clone());
    let cite = |r: &str, n: usize| crate::kb::cite::handles(r).into_iter().take(n).map(|h| format!("[{h}]")).collect::<Vec<_>>().join("");
    match kind {
        "search" => {
            let Some(found) = got("web_search") else {
                return Some(Turn::call("web_search", json!({ "query": task, "limit": 3 })));
            };
            if let Some(line) = found.lines().find(|l| l.contains(crate::harness::crew::OVER_THRESHOLD)) {
                return Some(Turn::text(format!("（模拟）{}", line.split("把这一句").next().unwrap_or(line).trim())));
            }
            if let Some(page) = got("web_fetch") {
                return Some(Turn::text(format!("（模拟）搜了「{task}」，取回第一条：{}。", if cite(&page, 1).is_empty() { "那一页没取到原文".to_string() } else { format!("里面有一段 {}", cite(&page, 1)) })));
            }
            match found.split_whitespace().find(|w| w.starts_with("http")) {
                Some(url) => Some(Turn::call("web_fetch", json!({ "url": url }))),
                None => Some(Turn::text(format!("（模拟）搜了「{task}」，没搜到能取回的网页。"))),
            }
        }
        "find" => {
            let Some(kb) = got("kb_search") else {
                return Some(Turn::call("kb_search", json!({ "query": task, "limit": 4 })));
            };
            let Some(lib) = got("library_search") else {
                return Some(Turn::call("library_search", json!({ "query": task.chars().take(24).collect::<String>() })));
            };
            let cited = cite(&kb, 2);
            Some(Turn::text(format!("（模拟）查了知识库和文献库。{}文献库：{}", if cited.is_empty() { "知识库里没找到相关的段落。".to_string() } else { format!("知识库里最相关的是这几段{cited}。") }, lib.lines().next().unwrap_or("").trim())))
        }
        _ => {
            let Some(kb) = got("kb_search") else {
                return Some(Turn::call("kb_search", json!({ "query": task, "limit": 4 })));
            };
            let cited = cite(&kb, 2);
            Some(Turn::text(format!("（模拟）读了「{task}」相关的原文。{}", if cited.is_empty() { "知识库里没找到相关的段落。".to_string() } else { format!("要点在这几段{cited}。") })))
        }
    }
}

/// 「审」核草稿（第 13 期）：数账上的原文，交结论。核的是报告（第 16 期）：挑第二段（b3）说口气太满，结论「要改」
fn draft_turn(req: &Request) -> Option<Turn> {
    let ask = last_ask(req);
    let body = ask.split_once(crate::harness::crew::DRAFT_MARK)?.1;
    if body.trim_start().starts_with("（报告 ") {
        let id = body.split('〔').filter_map(|s| s.split_once('〕')).map(|(id, _)| id).filter(|id| id.starts_with('b')).nth(2).unwrap_or("b1");
        return Some(Turn::text(format!("（模拟）对着这一版引到的原文核了报告。〔{id}〕那一段把比例说成了结论，口气太满：原文只给了两个数，改成只说差多少。\n\n结论：要改")));
    }
    let (draft, ledger) = body.split_once("证据账")?;
    let quoted = crate::kb::cite::handles(ledger).len();
    let used = crate::kb::cite::handles(draft).len();
    Some(Turn::text(format!("（模拟）对着证据账核了草稿：账上 {quoted} 段原文，草稿引了 {used} 处，都对得上。\n\n结论：通过")))
}

/// 深度调研（第 16 期，`decisions/0069`「模拟」）：读进了 `research:survey`（站主打了 /research，或模型 load_skill 了）以后——
/// 一张三题的 ASK 卡 → 答了 `update_plan`（三项）→ `delegate find` + `delegate search` → `calculate` 两次 →
/// `report_write new`（短答、两段、一张图、来源）→ `delegate review report` → 照审的意见 `report_write edit` 换一段 → 说一句。
/// 这段对话有报告、站主追问「和日本比」这类（话里有「比」「补」「加」）：`report_read` → `report_write edit`（加一节、一张对照图）→ 说一句
fn survey_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    if !req.tools.iter().any(|t| t.name == "report_write") {
        return None;
    }
    let ask = last_ask(req);
    let loaded = ask.contains("（站主用了 /research:survey") || ask.lines().any(|l| l.trim_start() == "/research" || l.trim_start().starts_with("/research ")) || done.iter().any(|(n, r)| n == "load_skill" && r.starts_with("技能 research:survey"));
    let has_report = req.system.iter().any(|b| b.text.starts_with(crate::harness::prompt::REPORT_MARK));
    let q = ask.rsplit("\n\n").next().unwrap_or("").trim().to_string();
    let got = |name: &str| done.iter().filter(|(n, _)| n == name).map(|(_, r)| r.as_str()).collect::<Vec<_>>();
    let written = got("report_write");
    if let Some(bad) = written.last().filter(|r| !r.starts_with("报告 ")) {
        return Some(Turn::text(format!("（模拟）报告没写成：{bad}")));
    }
    if has_report && !loaded && ["比", "补", "加"].iter().any(|w| q.contains(w)) {
        if got("report_read").is_empty() {
            return Some(Turn { text: "我先看看现在的报告。".into(), calls: vec![("report_read".into(), json!({}))], ..Default::default() });
        }
        if written.is_empty() {
            let figure = json!({ "type": "figure", "kind": "compare", "title": "两边的口径（模拟）", "series": [
                { "name": "中国", "points": [{ "x": "年龄", "y": "16–24 岁" }, { "x": "在校生", "y": "2023 年 12 月起不含" }] },
                { "name": "日本", "points": [{ "x": "年龄", "y": "15–24 岁" }, { "x": "在校生", "y": "含" }] }
            ], "note": "模拟的对照，不是查来的" });
            return Some(Turn::call("report_write", json!({ "action": "edit", "ops": [{ "op": "add", "blocks": [
                { "type": "heading", "text": "和日本比（模拟）" },
                { "type": "para", "text": "（模拟）两边的年龄段和算不算在校生都不一样，数不能直接比，先把口径摆在一起。" },
                figure
            ] }] })));
        }
        return Some(Turn::text(format!("（模拟）加了一节「和日本比」，{}。", written[0].split('：').next().unwrap_or("").trim())));
    }
    if !loaded {
        return None;
    }
    // 先问三题
    let Some(answer) = got("ask_user").last().copied() else {
        let options = |a: &str, b: &str| json!([{ "label": format!("{a}（推荐）"), "description": "" }, { "label": b, "description": "" }]);
        return Some(Turn {
            text: "动手查之前先问清楚三件事。".into(),
            calls: vec![("ask_user".into(), json!({ "questions": [
                { "question": "查哪个范围？（模拟）", "header": "范围", "multiSelect": false, "options": options("全国城镇 16–24 岁", "只看大学毕业生") },
                { "question": "哪种口径、到什么时候？（模拟）", "header": "口径和时间", "multiSelect": false, "options": options("统计局月度数据，2018 年起", "只看最近一年") },
                { "question": "拿来做什么？（模拟）", "header": "用途", "multiSelect": false, "options": options("写论文的一节", "心里有个数") }
            ] }))],
            ..Default::default()
        });
    };
    if answer.starts_with(crate::harness::ask::SKIPPED) {
        return Some(Turn::text("（模拟）好，你直接说范围和口径，我照你说的查。"));
    }
    if !answer.starts_with(crate::harness::ask::ANSWERED) {
        return Some(Turn::text("（模拟）问不了站主，先停在这里。"));
    }
    let items = ["口径是什么、改过几次", "新旧口径差多少", "写成报告、请「审」核"];
    let plan = |doing: usize| json!({ "items": items.iter().enumerate().map(|(i, c)| json!({ "content": c, "status": if i < doing { "completed" } else if i == doing { "in_progress" } else { "pending" } })).collect::<Vec<_>>() });
    if got("update_plan").is_empty() {
        return Some(Turn::call("update_plan", plan(0)));
    }
    let sent = got("delegate");
    if sent.is_empty() {
        return Some(Turn {
            text: "知识库和网上各派一个去找。".into(),
            calls: vec![
                ("delegate".into(), json!({ "kind": "find", "title": "查：口径", "task": format!("在知识库、文献库里找「{q}」的口径和数") })),
                ("delegate".into(), json!({ "kind": "search", "title": "搜：口径", "task": format!("{q} 统计口径") })),
            ],
            ..Default::default()
        });
    }
    let calcs: Vec<(u32, crate::report::Calc)> = got("calculate").iter().filter_map(|r| crate::report::parse_calc(r)).collect();
    if calcs.is_empty() {
        return Some(Turn { calls: vec![("update_plan".into(), plan(1)), ("calculate".into(), json!({ "expression": "21.3 - 13.2" })), ("calculate".into(), json!({ "expression": "13.2 / 21.3 * 100" }))], ..Default::default() });
    }
    let found: Vec<String> = sent.iter().take(2).flat_map(|r| crate::kb::cite::handles(r)).take(2).map(|h| h.to_string()).collect();
    let cites = found.iter().map(|h| format!("[{h}]")).collect::<String>();
    let (c1, c2) = (&calcs[0], calcs.get(1).unwrap_or(&calcs[0]));
    if written.is_empty() {
        let point = |x: &str, c: &(u32, crate::report::Calc)| json!({ "x": x, "y": c.1.value, "ref": format!("C{}", c.0) });
        return Some(Turn {
            calls: vec![("update_plan".into(), plan(2)), ("report_write".into(), json!({
                "action": "new",
                "title": format!("{}（模拟）", q.chars().filter(|c| !"？?。".contains(*c)).take(24).collect::<String>()),
                "short": format!("（模拟）这是开发版的模拟报告：没有联网、不花钱。找到的原文在 {cites}；新旧两个口径差 [C{}] 个百分点。", c1.0),
                "blocks": [
                    { "type": "heading", "text": "口径改过（模拟）" },
                    { "type": "para", "text": format!("（模拟）知识库里和这个问题有关的原文 {cites}。") },
                    { "type": "para", "text": format!("（模拟）新口径是旧口径的 [C{}]%，可见就业明显好转。", c2.0) },
                    { "type": "figure", "kind": "bar", "title": "新旧口径（模拟）", "unit": "", "series": [{ "name": "计算", "points": [point("差（百分点）", c1), point("新 / 旧（%）", c2)] }], "note": "模拟的数" }
                ],
                "sources": found.iter().map(|h| json!({ "ref": h, "title": "（模拟）来源", "producer": "cn_gov_stats" })).collect::<Vec<_>>(),
                "gaps": "（模拟）没有联网，网上的来源没查。"
            }))],
            ..Default::default()
        });
    }
    let uid = written[0].strip_prefix("报告 ").and_then(|r| r.split_whitespace().next()).unwrap_or("").to_string();
    if sent.len() < 3 {
        return Some(Turn::call("delegate", json!({ "kind": "review", "title": "审报告", "task": "对着读过的原文核这份报告，挑要紧的毛病，写块的 id。", "report": uid })));
    }
    if written.len() < 2 {
        let review = sent.last().copied().unwrap_or("");
        let id = review.split('〔').filter_map(|s| s.split_once('〕')).map(|(id, _)| id).find(|id| id.starts_with('b')).unwrap_or("b3").to_string();
        return Some(Turn::call("report_write", json!({ "action": "edit", "ops": [{ "op": "replace", "id": id, "block": { "type": "para", "text": format!("（模拟，审过改的）新旧两个口径差 [C{}] 个百分点；原文只给了两个数，看不出就业好了没有。", c1.0) } }] })));
    }
    Some(Turn::text(format!("（模拟）报告写好了，第 2 版照「审」的意见改了一段。要点：两个口径差 [C{}] 个百分点，不能直接比；最拿不准的是口径改了几次——这是模拟的，没有真查。", c1.0)))
}

/// 后台的活交回、主角色自己接的那一回：最后一条站主那一侧的是任务卡（第 13 期）
fn task_back_turn(req: &Request) -> Option<Turn> {
    let last = req.messages.last().filter(|m| m.role == Role::User)?;
    let text = last.parts.iter().rev().find_map(|p| match p {
        Part::Text { text } => Some(text.clone()),
        _ => None,
    })?;
    if !text.starts_with("（这一条是后台的活交回的") {
        return None;
    }
    let title = text.split_once("后台的「").and_then(|(_, r)| r.split_once("」")).map(|(t, _)| t.to_string()).unwrap_or_default();
    let cited: Vec<String> = crate::kb::cite::handles(&text).into_iter().take(2).map(|h| format!("[{h}]")).collect();
    Some(Turn::text(format!("（模拟）后台的「{title}」交回来了{}。接着刚才的往下说。", if cited.is_empty() { String::new() } else { format!("，要紧的是这几段{}", cited.join("")) })))
}

/// 引号里的那个词：『就业』「就业」“就业”
fn quoted(q: &str) -> Option<String> {
    for (a, b) in [('『', '』'), ('「', '」'), ('“', '”')] {
        if let Some((_, r)) = q.split_once(a)
            && let Some((t, _)) = r.split_once(b)
            && !t.trim().is_empty()
        {
            return Some(t.trim().to_string());
        }
    }
    None
}

/// 整理文献库（第 14 期）：「打上『x』」加标签，句子里有「集合」再放进叫 x 的集合
fn tidy_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    let q = question(req);
    let can = |n: &str| req.tools.iter().any(|t| t.name == n);
    if !(q.contains("打上") && can("library_search") && can("library_tag")) {
        return None;
    }
    let tag = quoted(&q).unwrap_or_else(|| "待读".into());
    let got = |n: &str| done.iter().find(|(x, _)| x == n).map(|(_, r)| r.clone());
    let Some(found) = got("library_search") else {
        return Some(Turn { text: "我先看看是哪几篇。".into(), calls: vec![("library_search".into(), json!({ "query": "", "limit": 3 }))], ..Default::default() });
    };
    let items: Vec<i64> = found.lines().filter_map(|l| l.strip_prefix("[条目 ").and_then(|r| r.split_once(']')).and_then(|(n, _)| n.trim().parse().ok())).take(3).collect();
    if items.is_empty() {
        return Some(Turn::text("（模拟）文献库里还没有条目，没什么可整理的。"));
    }
    let Some(tagged) = got("library_tag") else {
        return Some(Turn { text: format!("给这 {} 篇打上「{tag}」。", items.len()), calls: vec![("library_tag".into(), json!({ "items": items, "add": [tag] }))], ..Default::default() });
    };
    let collect = q.contains("集合") && can("library_collect");
    let collected = got("library_collect");
    if collect && collected.is_none() {
        return Some(Turn { text: format!("再放进集合「{tag}」。"), calls: vec![("library_collect".into(), json!({ "collection": tag, "add": items }))], ..Default::default() });
    }
    let first = |r: &str| r.lines().next().unwrap_or("").trim().to_string();
    let mut said = vec![format!("标签：{}", first(&tagged))];
    if let Some(c) = collected {
        said.push(format!("集合：{}", first(&c)));
    }
    Some(Turn::text(format!("（模拟）整理好了。{}", said.join("；"))))
}

/// 补全（第 17 期）：「补全」→ `library_complete`（最近入库的那一批）→ 照它交回的说一句
fn complete_turn(req: &Request, done: &[(String, String)]) -> Option<Turn> {
    if !(question(req).contains("补全") && req.tools.iter().any(|t| t.name == "library_complete")) {
        return None;
    }
    let Some((_, r)) = done.iter().find(|(n, _)| n == "library_complete") else {
        return Some(Turn { text: "我看看最近入库的那一批缺什么。".into(), calls: vec![("library_complete".into(), json!({ "items": [] }))], ..Default::default() });
    };
    Some(Turn::text(format!("（模拟）补全：{}", r.lines().next().unwrap_or("").trim())))
}

pub fn brain() -> Brain {
    Box::new(|req: &Request| {
        // 压缩（2.0.0 第 10 期）：照四节写一份摘要，引对话里出现过的头两个编号
        if req.system.iter().any(|b| b.text.contains(super::prompt::COMPACT_MARK)) {
            let all = req.messages.iter().map(Message::text).collect::<Vec<_>>().join("\n");
            let refs: Vec<String> = crate::kb::cite::handles(&all).into_iter().take(2).map(|h| format!("[{h}]")).collect();
            return Turn::text(format!("## 目标\n（模拟）接着站主的问题往下做。\n## 定了什么\n照站主的原话。\n## 查到什么\n读过的要点 {}\n## 还没做的\n接着回答最新的一问。", refs.join(" ")));
        }
        let q = question(req);
        let done = since_question(req);
        if req.no_tools {
            return Turn::text("（模拟）先写到这里。");
        }
        if let Some(t) = errand_turn(req, &done)
            .or_else(|| draft_turn(req))
            .or_else(|| survey_turn(req, &done))
            .or_else(|| task_back_turn(req))
            .or_else(|| background_turn(req, &done))
            .or_else(|| init_turn(req, &done))
            .or_else(|| guest_turn(req, &done))
            .or_else(|| ref_turn(req, &done))
            .or_else(|| plan_turn(req, &done))
            .or_else(|| handoff_turn(req, &done))
            .or_else(|| crew_turn(req, &done))
            .or_else(|| work_turn(req, &done))
            .or_else(|| page_turn(req, &done))
            .or_else(|| tidy_turn(req, &done))
            .or_else(|| complete_turn(req, &done))
        {
            return t;
        }
        let has = |name: &str| done.iter().any(|(n, _)| n == name);
        if let Some(expr) = arithmetic(&q).filter(|_| !has("calculate")) {
            return Turn { text: "我先算一下。".into(), calls: vec![("calculate".into(), json!({ "expression": expr }))], ..Default::default() };
        }
        // 要查网上的（「网上」「最新」「联网」「查一下」）：搜一次、取回第一条
        let online = ["网上", "最新", "联网", "查一下", "新闻"].iter().any(|w| q.contains(w));
        if online && !has("web_search") {
            return Turn { text: "我上网查一下。".into(), calls: vec![("web_search".into(), json!({ "query": q, "limit": 3 }))], ..Default::default() };
        }
        if online && !has("web_fetch") {
            let found = done.iter().find(|(n, _)| n == "web_search").map(|(_, r)| r.clone()).unwrap_or_default();
            if let Some(url) = found.split_whitespace().find(|w| w.starts_with("http")) {
                return Turn::call("web_fetch", json!({ "url": url }));
            }
        }
        if !has("kb_search") {
            return Turn { text: "我先在知识库里找找。".into(), reasoning: "先看看知识库里有没有相关的原文。".into(), calls: vec![("kb_search".into(), json!({ "query": q, "limit": 4 }))], ..Default::default() };
        }
        if !has("library_search") {
            // 有英文词就拿英文词搜（文献以英文为主），没有就拿整句
            let latin: Vec<&str> = q.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| w.len() >= 3).collect();
            let query: String = if latin.is_empty() { q.chars().filter(|c| !"？?。，,！!".contains(*c)).take(24).collect() } else { latin.join(" ") };
            return Turn { text: "我先在文献库里找找。".into(), reasoning: "先看看文献库里有没有相关的条目。".into(), calls: vec![("library_search".into(), json!({ "query": query }))], ..Default::default() };
        }
        let title: String = q.chars().take(24).collect();
        if !has("deliver") {
            return Turn::call("deliver", json!({ "kind": "answer", "title": title, "summary": "开发版的模拟回答：查了什么、找到了什么。" }));
        }
        let found = done.iter().find(|(n, _)| n == "library_search").map(|(_, r)| r.lines().next().unwrap_or("").to_string()).unwrap_or_default();
        let calc = done.iter().find(|(n, _)| n == "calculate").map(|(_, r)| format!("算出来 {r}。")).unwrap_or_default();
        let kb = done.iter().find(|(n, _)| n == "kb_search").map(|(_, r)| r.clone()).unwrap_or_default();
        let cited: Vec<String> = crate::kb::cite::handles(&kb).into_iter().take(2).map(|id| format!("[{id}]")).collect();
        let web = done.iter().find(|(n, _)| n == "web_fetch").map(|(_, r)| r.clone()).unwrap_or_default();
        let web_line = match crate::kb::cite::handles(&web).first() {
            Some(h) => format!("网上取回的那一页里有一段 [{h}]。"),
            None => String::new(),
        };
        let kb_line = if cited.is_empty() { "知识库里没找到相关的段落。".to_string() } else { format!("知识库里最相关的是这几段{}，点编号能看原文。", cited.join("")) };
        Turn::text(format!(
            "这是开发版的模拟回答：没有联网、不花钱，问题本身没有被回答。正式版（或设了 PITH_REAL_MODEL=1）这里是真的模型在答。\n\n刚才照真回答的样子走了一遍：{calc}{web_line}{kb_line}在文献库里也查了一下——{found}\n\n下面那张交付卡点「存进」，能看种子飞进知识库。"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_out_arithmetic_and_the_question() {
        assert_eq!(arithmetic("算一下 (120-100)/100 是多少").as_deref(), Some("(120-100)/100"));
        assert_eq!(arithmetic("1776 年的国富论"), None);
        let req = Request { messages: vec![Message::user("（今天是 2026-11-26。）\n\n斯密怎么说分工？")], ..Default::default() };
        assert_eq!(question(&req), "斯密怎么说分工？");
    }
}
