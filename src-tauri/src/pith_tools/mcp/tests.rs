use std::io::{BufReader, Cursor};
use std::os::unix::fs::MetadataExt;

use super::super::{
    manifest,
    tests::{example_data, fixture},
};
use super::*;
use crate::db::{self, tests::temp_dir};
use crate::local::{LocalModels, Mode};
use crate::paths::DataPaths;

#[test]
fn stdio_session_lists_calls_and_refreshes_access() {
    if !crate::project::undo::git_for_tests() {
        return;
    }
    let (_dir, gui) = fixture("mcp-session", Mode::Off);
    example_data(&gui);
    let paths = gui.paths.clone();
    let (input, client) = io::pipe().unwrap();
    let (replies, output) = io::pipe().unwrap();
    let (tx, rx) = mpsc::channel::<Value>();

    thread::scope(|scope| {
        scope.spawn(move || {
            serve_at_interval(
                BufReader::new(input),
                Arc::new(Mutex::new(output)),
                || {
                    let mut state = AppState::open_for_tools(paths.clone())?;
                    state.local = Arc::new(LocalModels::new(Mode::Off, state.studio().llm()));
                    Ok(state)
                },
                Duration::from_millis(20),
            )
            .unwrap();
        });
        scope.spawn(move || {
            for line in BufReader::new(replies).lines() {
                tx.send(serde_json::from_str(&line.unwrap()).unwrap())
                    .unwrap();
            }
        });
        let mut client = client;
        let receive = || rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let mut id = 0;
        let mut request = |client: &mut io::PipeWriter, method: &str, params: Value| {
            id += 1;
            writeln!(
                client,
                "{}",
                json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
            )
            .unwrap();
            let reply = receive();
            assert_eq!(reply["id"], id, "{reply}");
            reply
        };

        let early = request(&mut client, "tools/list", json!({}));
        assert_eq!(early["result"]["tools"].as_array().unwrap().len(), 11);
        let hello = request(
            &mut client,
            "initialize",
            json!({
                "protocolVersion":"2024-11-05","clientInfo":{"name":"Claude-AI"}
            }),
        );
        let hello = &hello["result"];
        assert_eq!(hello["protocolVersion"], "2024-11-05");
        assert_eq!(hello["capabilities"]["tools"]["listChanged"], true);
        assert_eq!(
            hello["serverInfo"],
            json!({"name":"pith","title":"Pith","version":env!("CARGO_PKG_VERSION")})
        );
        assert!(hello["instructions"].as_str().unwrap().chars().count() <= 400);
        for method in [
            "notifications/initialized",
            "notifications/cancelled",
            "unknown/notification",
        ] {
            writeln!(client, "{}", json!({"jsonrpc":"2.0","method": method})).unwrap();
        }
        assert_eq!(request(&mut client, "ping", json!({}))["result"], json!({}));

        let reply = request(&mut client, "tools/list", json!({}));
        let tools = reply["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 11);
        for (tool, spec) in tools.iter().zip(manifest()) {
            let rendered = spec.render(Detail::Full);
            assert_eq!(tool["name"], rendered.name);
            assert_eq!(tool["title"], rendered.title);
            assert_eq!(tool["description"], rendered.description);
            assert_eq!(tool["inputSchema"], rendered.params);
            assert_eq!(tool["annotations"]["openWorldHint"], false);
            assert_eq!(
                tool["annotations"]["readOnlyHint"],
                ![
                    "pith_save_note",
                    "pith_save_skill",
                    "pith_save_chat",
                    "pith_merge_notes",
                    "pith_supersede"
                ]
                .contains(&spec.name.as_str())
            );
        }

        // 先标取代，再合并同一套样例笔记。
        let mut specs: Vec<_> = manifest().iter().collect();
        specs.sort_by_key(|spec| spec.name == "pith_merge_notes");
        for spec in specs {
            let example = spec
                .examples
                .iter()
                .find(|example| example.expect.error.is_none())
                .unwrap();
            let reply = request(
                &mut client,
                "tools/call",
                json!({"name":spec.name,"arguments":example.args}),
            );
            let result = &reply["result"];
            assert_eq!(result["isError"], false, "{}: {reply}", spec.name);
            assert!(
                result["structuredContent"].is_object(),
                "{}: {reply}",
                spec.name
            );
            assert_eq!(result["content"][0]["type"], "text");
            if let Some(expected) = &example.expect.contains {
                assert!(
                    result["content"][0]["text"]
                        .as_str()
                        .unwrap()
                        .contains(expected),
                    "{reply}"
                );
            }
            for (k, v) in example.expect.data.iter().flatten() {
                assert_eq!(&result["structuredContent"][k], v, "{}", spec.name);
            }
        }
        let rows = crate::notes::log_list(&gui.studio(), 20).unwrap();
        let merge = rows.iter().find(|row| row.entry.action == "merge").unwrap();
        assert_eq!(merge.entry.client, "claude-ai");
        assert_eq!(merge.entry.hashes.get("Notes/简单抽样.md"), Some(&None));
        gui.with_db(|c| {
            let sql = "SELECT count(*) FROM tool_calls WHERE family = 'claude' AND calls = 1 AND last_at IS NOT NULL";
            assert_eq!(c.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap(), 11);
            Ok(())
        }).unwrap();

        let bad = request(
            &mut client,
            "tools/call",
            json!({"name":"pith_search","arguments":{"q":42}}),
        );
        assert_eq!(bad["result"]["isError"], true);
        assert!(
            bad["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains('\n')
        );
        assert_eq!(
            request(&mut client, "tools/call", json!({"name":"missing"}))["error"]["code"],
            -32602
        );
        assert_eq!(
            request(&mut client, "missing", json!({}))["error"]["code"],
            -32601
        );
        writeln!(client, "{}", json!({"jsonrpc":"2.0","id":"invalid"})).unwrap();
        assert_eq!(receive()["error"]["code"], -32600);
        writeln!(client, "garbage").unwrap();
        let invalid_json = receive();
        assert_eq!(invalid_json["id"], Value::Null);
        assert_eq!(invalid_json["error"]["code"], -32700);

        let matrix =
            serde_json::to_value(access::set(&gui, "claude", "pith_save_note", false).unwrap())
                .unwrap();
        assert_eq!(matrix["families"].as_array().unwrap().len(), 6);
        assert_eq!(
            matrix["families"][0],
            json!({"slug":"claude","label":"Claude","seen":true,"client":"Claude-AI"})
        );
        assert_eq!(
            matrix["tools"][0]["cells"][0],
            json!({"family":"claude","enabled":false,"calls":1})
        );
        assert_eq!(
            matrix["tools"][0]["cells"][1],
            json!({"family":"chatgpt","enabled":true,"calls":0})
        );
        assert_eq!(
            matrix["command"],
            wrapper_path(&gui.studio()).unwrap().to_str().unwrap()
        );
        assert_eq!(
            receive(),
            json!({"jsonrpc":"2.0","method":"notifications/tools/list_changed"})
        );
        let list = request(&mut client, "tools/list", json!({}));
        let list = list["result"]["tools"].as_array().unwrap();
        assert_eq!(list.len(), 10);
        assert!(list.iter().all(|tool| tool["name"] != "pith_save_note"));
        let off = request(
            &mut client,
            "tools/call",
            json!({"name":"pith_save_note","arguments":{}}),
        );
        assert_eq!(off["result"]["isError"], true);
        assert!(
            off["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("关闭")
        );
        gui.with_db(|c| {
            let mut s = c
                .prepare("SELECT calls FROM tool_calls WHERE family = 'claude' AND tool = ?1")
                .unwrap();
            assert_eq!(
                s.query_row(["pith_save_note"], |r| r.get::<_, i64>(0))
                    .unwrap(),
                1
            );
            assert_eq!(
                s.query_row(["pith_search"], |r| r.get::<_, i64>(0))
                    .unwrap(),
                2
            );
            Ok(())
        })
        .unwrap();
        drop(client);
    });

    let responses = Arc::new(Mutex::new(Vec::new()));
    serve(
        Cursor::new(concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2099-01-01\",\"clientInfo\":{\"name\":\"ChatGPT Desktop\"}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n",
        )),
        responses.clone(),
        || AppState::open_for_tools(gui.paths.clone()),
    );
    let responses = responses.lock().unwrap();
    let mut responses = responses
        .lines()
        .map(|line| serde_json::from_str::<Value>(&line.unwrap()).unwrap());
    assert_eq!(
        responses.next().unwrap()["result"]["protocolVersion"],
        VERSIONS[0]
    );
    let list = responses.next().unwrap();
    assert!(
        list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "pith_save_note")
    );
    assert!(responses.next().is_none());
}

#[test]
fn missing_db_returns_an_error_for_every_request() {
    let dir = temp_dir("mcp-missing");
    let paths = DataPaths::new(dir.join("data"));
    let responses = Arc::new(Mutex::new(Vec::new()));
    serve(
        Cursor::new(concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\"}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"}\n",
        )),
        responses.clone(),
        || AppState::open_for_tools(paths.clone()),
    );
    let responses = responses.lock().unwrap();
    let replies: Vec<_> = responses
        .lines()
        .map(|line| serde_json::from_str::<Value>(&line.unwrap()).unwrap())
        .collect();
    assert_eq!(replies.len(), 3);
    for (i, reply) in replies.iter().enumerate() {
        assert_eq!(reply["id"], i + 1);
        assert_eq!(
            reply["error"],
            json!({"code":-32000,"message":"先打开一次 Pith。"})
        );
    }
    assert!(!paths.root.exists());
}

#[test]
fn tools_refuse_an_old_or_newer_db_without_changing_it() {
    let dir = temp_dir("mcp-db-version");
    let paths = DataPaths::new(dir.to_path_buf());
    let c = rusqlite::Connection::open(&paths.library_db).unwrap();
    c.execute_batch("CREATE TABLE sample (id INTEGER); INSERT INTO sample VALUES (42);")
        .unwrap();
    for (version, expected) in [
        (db::latest() - 1, "先打开一次 Pith。".into()),
        (
            db::latest() + 1,
            db::newer_version(db::latest() + 1, db::latest()),
        ),
    ] {
        c.pragma_update(None, "user_version", version).unwrap();
        let before = fs::read(&paths.library_db).unwrap();
        assert_eq!(
            AppState::open_for_tools(paths.clone()).err().unwrap(),
            expected
        );
        assert_eq!(db::user_version(&c).unwrap(), version);
        assert_eq!(fs::read(&paths.library_db).unwrap(), before);
        assert_eq!(fs::read_dir(&paths.root).unwrap().count(), 1);
    }
}

#[test]
fn wrapper_is_executable_and_only_replaced_on_content_change() {
    let dir = temp_dir("mcp-wrapper");
    let studio = Studio::new(dir.join("Studio"));
    let path = wrapper_path(&studio).unwrap();
    assert_eq!(path, studio.cli().join("bin/pith-mcp"));
    let exe = Path::new("/Pith Dev \"beta\"/pith$");
    write_wrapper(&studio, exe).unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "#!/bin/sh\nexec \"/Pith Dev \\\"beta\\\"/pith\\$\" --mcp \"$@\"\n"
    );
    let first = fs::metadata(&path).unwrap();
    assert_eq!(first.permissions().mode() & 0o777, 0o755);
    write_wrapper(&studio, exe).unwrap();
    let same = fs::metadata(&path).unwrap();
    assert_eq!(same.ino(), first.ino());
    assert_eq!(same.modified().unwrap(), first.modified().unwrap());
    write_wrapper(&studio, Path::new("/Pith.app/Contents/MacOS/pith")).unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "#!/bin/sh\nexec \"/Pith.app/Contents/MacOS/pith\" --mcp \"$@\"\n"
    );
    assert_ne!(fs::metadata(&path).unwrap().ino(), first.ino());
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o755
    );
}
