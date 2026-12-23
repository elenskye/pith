//! 真的 `pith --mcp` 进程里写实验：它再起真的 `pith --lab-check`。App 关着外部 Agent 也走这条路。
//! `PITH_BIN` 指到打好的包里就测那一份（scripts/lab-probe.sh）。

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};

use serde_json::{Value, json};

struct Mcp {
    child: Child,
    out: BufReader<std::process::ChildStdout>,
}

impl Mcp {
    fn start(data: &std::path::Path) -> Self {
        let mut child = Command::new(std::env::var("PITH_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_pith").into())).arg("--mcp").env("PITH_DATA_DIR", data)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        // 一直不回话的，到点结束它，读的那边就断了
        let pid = child.id().to_string();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(90));
            let _ = Command::new("kill").arg(pid).status();
        });
        let out = BufReader::new(child.stdout.take().unwrap());
        let mut mcp = Self { child, out };
        mcp.ask("initialize", json!({ "protocolVersion": "2024-11-05", "clientInfo": { "name": "claude-code" } }));
        mcp
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        let input = self.child.stdin.as_mut().unwrap();
        writeln!(input, "{}", json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })).unwrap();
        loop {
            let mut line = String::new();
            assert!(self.out.read_line(&mut line).unwrap() > 0, "MCP 进程退了");
            let reply: Value = serde_json::from_str(&line).unwrap();
            if reply["id"] == 1 {
                return reply["result"].clone();
            }
        }
    }

    fn call(&mut self, name: &str, arguments: Value) -> (bool, String, Value) {
        let mut result = self.ask("tools/call", json!({ "name": name, "arguments": arguments }));
        let text = result["content"][0]["text"].as_str().unwrap_or_default().to_string();
        (result["isError"] == false, text, result["structuredContent"].take())
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn an_mcp_process_checks_and_writes_labs() {
    let data = std::env::temp_dir().join(format!("pith-lab-mcp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    pith_lib::prepare_data(&data);
    let dir = data.join("Studio/WonderLab/bayes-update");
    let spec: Value = serde_json::from_str(include_str!("../../src/lab/samples/bayes-update/spec.json")).unwrap();
    let canvas = include_str!("../../src/lab/samples/bayes-update/canvas.js");
    let model = "claude-opus-5-6";
    let mut mcp = Mcp::start(&data);

    // 不过的：死循环、不变量，都没写文件
    let stuck = canvas.replace("function compute(params, step) {", "function compute(params, step) { while (params.prior > 0.9) {}");
    let (ok, text, _) = mcp.call("pith_lab_write", json!({ "name": "bayes-update", "spec": spec, "canvas": stuck, "model": model }));
    assert!(!ok && text.contains("死循环") && text.contains("第 1 次"), "{text}");
    let off = canvas.replace("hit / (hit + miss)", "hit");
    let (ok, text, _) = mcp.call("pith_lab_write", json!({ "name": "bayes-update", "spec": spec, "canvas": off, "model": model }));
    assert!(!ok && text.contains("invariants.0") && text.contains("第 2 次"), "{text}");
    assert!(!dir.exists());

    let begun = std::time::Instant::now();
    let (ok, text, first) = mcp.call("pith_lab_write", json!({ "name": "bayes-update", "spec": spec, "canvas": canvas, "model": model }));
    assert!(ok, "{text}");
    eprintln!("检查器：整份查完并写好 {} 毫秒", begun.elapsed().as_millis());
    // 只改声明，代码一个字节不动
    let mut next = spec.clone();
    next["goal"] = json!("只换这一句。");
    let (ok, text, second) = mcp.call("pith_lab_write", json!({ "name": "bayes-update", "spec": next, "rev": first["rev"], "model": model }));
    assert!(ok, "{text}");
    assert_eq!((&second["changed"], &second["id"]), (&json!(["spec.json"]), &first["id"]));
    assert_eq!(std::fs::read_to_string(dir.join("canvas.js")).unwrap(), canvas);
    // 旧的 rev 不收
    let (ok, _, _) = mcp.call("pith_lab_write", json!({ "name": "bayes-update", "spec": spec, "rev": first["rev"], "model": model }));
    assert!(!ok);
    let (ok, text, read) = mcp.call("pith_lab_read", json!({ "name": "bayes-update" }));
    assert!(ok && text.contains("检查：过了") && text.contains("只换这一句"), "{text}");
    assert_eq!((&read["rev"], &read["passed"]), (&second["rev"], &json!(true)));
    drop(mcp);
    std::fs::remove_dir_all(&data).unwrap();
}
