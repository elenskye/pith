use std::io::{Cursor, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

use super::*;
use crate::local::Mode;
use crate::pith_tools::{Family, manifest, tests::fixture};

const HOST: &str = "mcp.pith.test";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

struct TestReply {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl TestReply {
    fn header(&self, key: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }
}

fn send(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> TestReply {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    write!(
        stream,
        "{method} {path} HTTP/1.0\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    )
    .unwrap();
    for (name, value) in headers {
        write!(stream, "{name}: {value}\r\n").unwrap();
    }
    write!(stream, "\r\n{body}").unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (head, body) = response.split_once("\r\n\r\n").unwrap();
    let mut lines = head.lines();
    let status = lines
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let headers = lines
        .map(|line| {
            let (k, v) = line.split_once(':').unwrap();
            (k.to_owned(), v.trim().to_owned())
        })
        .collect();
    TestReply {
        status,
        headers,
        body: body.into(),
    }
}

#[test]
fn http_pair_list_write_refresh_and_disconnect() {
    assert!(
        crate::project::undo::git_for_tests(),
        "存笔记的测试需要 git"
    );
    let (_dir, state) = fixture("remote-http", Mode::Off);
    let state = Arc::new(state);
    let server = match tiny_http::Server::http((Ipv4Addr::LOCALHOST, 0)) {
        Ok(server) => Some(Arc::new(server)),
        Err(e)
            if e.downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied) =>
        {
            eprintln!("沙箱禁止回环监听，直接测试 HTTP 分派");
            None
        }
        Err(e) => panic!("{e}"),
    };
    let addr = server.as_ref().map(|s| s.server_addr().to_ip().unwrap());
    let port = addr.map_or(8776, |a| a.port());
    let http = Arc::new(Http::new(
        &state,
        Auth::new(oauth::Saved::default(), false),
        Arc::default(),
        HOST.into(),
        port,
    ));
    let thread = server.as_ref().map(|server| {
        let (server, http, state) = (server.clone(), http.clone(), state.clone());
        std::thread::spawn(move || {
            let handler = http.clone();
            serve(&server, &http, &Arc::default(), false, move |r| {
                handler.handle(&state, r, false);
            });
        })
    });
    let request = |method: &str, path: &str, headers: &[(&str, &str)], body: &str| {
        if let Some(addr) = addr {
            return send(addr, method, path, headers, body);
        }
        let req = Req {
            method: method.into(),
            url: path.into(),
            body: body.as_bytes().to_vec(),
            headers: headers
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect(),
        };
        let reply = http.base(&req).map_or_else(
            || Reply::empty(403),
            |base| http.route(&state, &req, &base).unwrap(),
        );
        TestReply {
            status: reply.status,
            body: reply.body,
            headers: reply
                .headers
                .into_iter()
                .map(|(k, v)| (k.into(), v))
                .chain(
                    reply
                        .content_type
                        .map(|v| ("Content-Type".into(), v.into())),
                )
                .collect(),
        }
    };

    let missing = request("POST", "/mcp", &[("Host", HOST)], "");
    assert_eq!(missing.status, 401);
    assert_eq!(
        missing.header("WWW-Authenticate"),
        Some(
            "Bearer resource_metadata=\"https://mcp.pith.test/.well-known/oauth-protected-resource\""
        )
    );
    assert_eq!(
        request("GET", RESOURCE, &[("Host", "elsewhere.test")], "").status,
        403
    );
    assert_eq!(
        request(
            "GET",
            RESOURCE,
            &[("Host", HOST), ("Origin", "https://elsewhere.test")],
            ""
        )
        .status,
        403
    );
    let local = format!("localhost:{port}");
    let same_origin = format!("http://{local}");
    let forwarded = [
        ("Host", local.as_str()),
        ("Origin", &same_origin),
        ("X-Forwarded-Host", HOST),
        ("X-Forwarded-Proto", "https"),
    ];
    let resource = request("GET", RESOURCE, &forwarded, "").json();
    assert_eq!(resource["resource"], format!("{same_origin}/mcp"));
    for path in [SERVER, OPENID] {
        let meta = request("GET", path, &forwarded, "").json();
        assert_eq!(meta["issuer"], same_origin);
        assert_eq!(
            meta["authorization_endpoint"],
            format!("{same_origin}/authorize")
        );
    }
    assert_eq!(
        request("GET", RESOURCE, &[("Host", HOST)], "").json()["resource"],
        "https://mcp.pith.test/mcp"
    );

    let login = |callback: &str| {
        let pair = http.auth(&state, Auth::open).unwrap().unwrap();
        let registration = request(
            "POST",
            "/register",
            &[("Host", HOST)],
            &json!({
                "client_name": "Muse",
                "redirect_uris": [callback],
                "token_endpoint_auth_method": "none"
            })
            .to_string(),
        );
        assert_eq!(registration.status, 201);
        let client = registration.json()["client_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let waiting = request(
            "GET",
            &format!(
                "/authorize?response_type=code&client_id={client}&code_challenge={CHALLENGE}&code_challenge_method=S256"
            ),
            &[("Host", HOST)],
            "",
        );
        assert_eq!(waiting.status, 200);
        assert!(waiting.body.contains(&format!(">{}<", pair.code)));
        let cookie = waiting
            .header("Set-Cookie")
            .unwrap()
            .split(';')
            .next()
            .unwrap();
        let asks = http.auth(&state, |a| a.asks()).unwrap();
        assert_eq!(asks.len(), 1);
        let ask = &asks[0];
        assert_eq!(ask.pair, pair.code);
        assert!(http.auth(&state, |a| a.answer(&ask.id, true)).unwrap());
        let status = request(
            "GET",
            &format!("/authorize/status?id={}", ask.id),
            &[("Host", HOST), ("Cookie", cookie)],
            "",
        );
        let to = status.json()["to"].as_str().unwrap().to_owned();
        let code = oauth::form(to.split_once('?').unwrap().1)["code"].clone();
        let tokens = request(
            "POST",
            "/token",
            &[("Host", HOST)],
            &format!(
                "grant_type=authorization_code&code={code}&client_id={client}&code_verifier={VERIFIER}"
            ),
        );
        assert_eq!(tokens.status, 200, "{}", tokens.body);
        (client, tokens.json())
    };
    let (client, tokens) = login("https://claude.com/callback");
    let bearer = format!("Bearer {}", tokens["access_token"].as_str().unwrap());
    let headers = [("Host", HOST), ("Authorization", &bearer)];
    let rpc = |method: &str, params: Value| json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
    let hello = rpc(
        "initialize",
        json!({"protocolVersion":"2025-11-25","clientInfo":{"name":"ChatGPT"}}),
    );
    let init = request("POST", "/mcp", &headers, &hello.to_string());
    assert_eq!(init.status, 200);
    let session = init.header(SESSION).unwrap();
    let session_headers = [headers[0], headers[1], (SESSION, session)];
    assert_eq!(request("GET", "/mcp", &session_headers, "").status, 405);
    let seen: String = state
        .with_db(|c| {
            c.query_row(
                "SELECT name FROM tool_clients WHERE family = 'claude'",
                [],
                |r| r.get(0),
            )
            .map_err(crate::common::err)
        })
        .unwrap();
    assert_eq!(seen, "Muse");

    let list = rpc("tools/list", json!({}));
    let listed = request("POST", "/", &session_headers, &list.to_string());
    assert_eq!(listed.header("Content-Type"), Some("application/json"));
    assert_eq!(listed.status, 200);
    let output = Arc::new(Mutex::new(Vec::new()));
    let local_init = rpc(
        "initialize",
        json!({"clientInfo":{"name":"Claude Desktop"}}),
    );
    let paths = state.paths.clone();
    mcp::serve(
        Cursor::new(format!("{local_init}\n{list}\n")),
        output.clone(),
        move || AppState::open_for_tools(paths.clone()),
    );
    let output = lock(&output);
    let local_list: Value =
        serde_json::from_slice(output.split(|b| *b == b'\n').nth(1).unwrap()).unwrap();
    assert_eq!(
        local_list["result"]["tools"],
        listed.json()["result"]["tools"]
    );
    assert!(!local_list["result"]["tools"].as_array().unwrap().is_empty());

    // 两万位作者的名单过得去；没授权的、授权不对的、别的路径照旧 1 MB
    let wide = rpc("tools/call", json!({ "name": "没有这件", "arguments": { "creators": "名".repeat(1 << 20) } }));
    assert_eq!(request("POST", "/mcp", &session_headers, &wide.to_string()).status, 200);
    let room = |path: &str, token: Option<&str>| {
        let headers = token.map(|t| ("Authorization".to_string(), t.to_string())).into_iter().collect();
        http.room(&state, &Req { method: "POST".into(), url: path.into(), headers, body: vec![] })
    };
    assert_eq!(room("/mcp", Some(&bearer)), CALL_MAX);
    for (path, token) in [("/mcp", None), ("/mcp", Some("Bearer wrong")), ("/register", Some(bearer.as_str()))] {
        assert_eq!(room(path, token), BODY_MAX, "{path} {token:?}");
    }

    let notice = json!([{"jsonrpc":"2.0","method":"notifications/initialized"},{"jsonrpc":"2.0","id":5,"result":{}}]);
    assert_eq!(
        request("POST", "/mcp", &headers, &notice.to_string()).status,
        202
    );
    let arguments = &manifest()
        .iter()
        .find(|s| s.name == "pith_save_note")
        .unwrap()
        .examples[0]
        .args;
    let call = rpc(
        "tools/call",
        json!({"name":"pith_save_note","arguments":arguments}),
    );
    let written = request("POST", "/mcp", &session_headers, &call.to_string()).json();
    assert_eq!(written["result"]["isError"], false, "{written}");
    let path = written["result"]["structuredContent"]["path"]
        .as_str()
        .unwrap();
    assert!(
        std::fs::read_to_string(state.studio().root.join(path))
            .unwrap()
            .contains("抽样需要检查覆盖范围")
    );

    let report = rpc("tools/call", json!({
        "name": "pith_report_write",
        "arguments": {"folder":"Reports/试写", "file":"01-绪论.md", "markdown":"# 云端报告", "model":"gpt-6.2-sol"}
    }));
    let written = request("POST", "/mcp", &session_headers, &report.to_string()).json();
    assert_eq!(written["result"]["structuredContent"]["path"], "Reports/试写/01-绪论.md", "{written}");
    assert_eq!(std::fs::read_to_string(state.studio().root.join("Reports/试写/01-绪论.md")).unwrap(), "# 云端报告");

    let readback = rpc("tools/call", json!({"name":"pith_deck_readback","arguments":{"deck":"不存在"}}));
    let mut write = rpc("tools/call", json!({"name":"pith_deck_write","arguments":{"deck":"批量稿","file":"大纲.md","markdown":"# 不写","model":"test"}}));
    write["id"] = json!(2);
    let batch = request("POST", "/mcp", &session_headers, &json!([write, readback]).to_string()).json();
    assert_eq!(batch[0]["result"]["isError"], true);
    assert!(batch[0].to_string().contains(crate::decks::READBACK_ALONE));
    assert!(!state.studio().decks().join("批量稿").exists());

    let (_, other) = login("https://chatgpt.com/callback");
    let other_bearer = format!("Bearer {}", other["access_token"].as_str().unwrap());
    assert_eq!(
        request(
            "POST",
            "/mcp",
            &[
                ("Host", HOST),
                ("Authorization", &other_bearer),
                (SESSION, session)
            ],
            &hello.to_string()
        )
        .status,
        404
    );

    let refresh = request(
        "POST",
        "/token",
        &[("Host", HOST)],
        &format!(
            "grant_type=refresh_token&client_id={client}&refresh_token={}",
            tokens["refresh_token"].as_str().unwrap()
        ),
    );
    assert_eq!(refresh.status, 200);
    let next = format!(
        "Bearer {}",
        refresh.json()["access_token"].as_str().unwrap()
    );
    let next_headers = [("Host", HOST), ("Authorization", &next), (SESSION, session)];
    assert_eq!(
        request("POST", "/mcp", &next_headers, &list.to_string()).status,
        200
    );
    assert_eq!(request("DELETE", "/mcp", &next_headers, "").status, 200);
    assert_eq!(
        request("POST", "/mcp", &next_headers, &list.to_string()).status,
        404
    );

    let old = super::super::load_auth(&state).unwrap();
    let ticket = oauth::ticket();
    let next_token = refresh.json()["access_token"].as_str().unwrap().to_owned();
    let (grant, client) = http
        .auth(&state, |a| a.check(&next_token))
        .unwrap()
        .unwrap();
    http.auth(&state, |a| a.revoke(&grant)).unwrap();
    // HTTP 已认出授权，等分派时授权刚被断开。
    let mut second = call.clone();
    second["id"] = json!(2);
    let batch = Req {
        method: "POST".into(),
        url: "/mcp".into(),
        headers: Vec::new(),
        body: serde_json::to_vec(&[call, second]).unwrap(),
    };
    let reply = http.mcp(&state, &batch, &next_token, &grant, client);
    let errors: Value = serde_json::from_str(&reply.body).unwrap();
    for (response, id) in errors.as_array().unwrap().iter().zip([1, 2]) {
        assert_eq!(response["id"], id);
        assert_eq!(response["error"]["code"], -32000);
    }
    assert_eq!(errors.as_array().unwrap().len(), 2);
    lock(&http.saver).save(&state, ticket, &old).unwrap();
    let saved = super::super::load_auth(&state).unwrap();
    assert_eq!(saved.grants.len(), 1);
    assert_eq!(saved.grants[0].family, Family::ChatGpt);
    assert_eq!(
        request("POST", "/mcp", &next_headers, &list.to_string()).status,
        401
    );

    http.close(&state);
    if let (Some(server), Some(thread)) = (server, thread) {
        server.unblock();
        thread.join().unwrap();
    }
}

/// 云端的取消按（授权, 会话号, id）认：别的授权取消不了，没带会话号又分不清时不动
#[test]
fn cancel_reaches_only_the_call_it_names() {
    use crate::pith_tools::mcp::tests::wait_stuck;
    let (_dir, state) = fixture("remote-cancel", Mode::Off);
    let mut auth = Auth::new(oauth::Saved::default(), false);
    let tokens = [auth.trust("甲", "claude-ai"), auth.trust("乙", "claude-ai")];
    let http = Http::new(&state, auth, Arc::default(), HOST.into(), 1);
    let post = |who: usize, session: Option<&str>, body: Value| {
        let mut headers = vec![("Host".to_string(), HOST.to_string()), ("Authorization".into(), format!("Bearer {}", tokens[who]))];
        headers.extend(session.map(|s| (SESSION.to_string(), s.to_string())));
        http.route(&state, &Req { method: "POST".into(), url: "/mcp".into(), headers, body: body.to_string().into_bytes() }, "https://x").unwrap()
    };
    let hello = json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{}});
    let session = || post(0, None, hello.clone()).headers.iter().find(|(k, _)| *k == SESSION).unwrap().1.clone();
    let (one, two) = (session(), session());
    let call = |id: Value| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"test_stuck","arguments":{}}});
    let cancel = |id: Value| json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":id}});
    std::thread::scope(|scope| {
        let start = |session: Option<&str>, id: Value, n: usize| {
            let (session, body) = (session.map(str::to_string), call(id));
            let post = &post;
            let running = scope.spawn(move || post(0, session.as_deref(), body));
            wait_stuck(&state, n);
            running
        };
        let first = start(Some(&one), json!(1), 1);
        let second = start(Some(&two), json!(1), 2);
        let third = start(None, json!("1"), 3);
        assert_eq!(post(1, None, cancel(json!("1"))).status, 202);
        post(0, None, cancel(json!(1)));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!first.is_finished() && !second.is_finished() && !third.is_finished(), "别家的、分不清的都不动");
        post(0, Some(&two), cancel(json!(1)));
        let reply = second.join().unwrap();
        assert_eq!((reply.status, reply.body.as_str()), (202, ""), "取消了的不回话");
        assert!(!first.is_finished() && !third.is_finished());
        // 只剩一处了，不带会话号也认得出
        post(0, None, cancel(json!(1)));
        assert_eq!(first.join().unwrap().status, 202);
        // 一批里：取消了的没有回话，别的照回
        let batch = scope.spawn(|| post(0, Some(&one), json!([call(json!(7)), call(json!(8)), {"jsonrpc":"2.0","id":9,"method":"ping"}])));
        wait_stuck(&state, 4);
        post(0, Some(&one), cancel(json!(8)));
        post(0, Some(&one), cancel(json!(7)));
        let replies: Value = serde_json::from_str(&batch.join().unwrap().body).unwrap();
        assert_eq!(replies, json!([{"jsonrpc":"2.0","id":9,"result":{}}]));
        post(0, None, cancel(json!("1")));
        assert_eq!(third.join().unwrap().status, 202);
        // 一批里办完了的、看不懂的（没写 jsonrpc）不占着 id：整批还没完，别处同一个 id 照样取消得了
        let ping = |id: i64| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"test_none","arguments":{}}});
        let unsound = json!({"id":31,"method":"tools/call","params":{"name":"test_stuck","arguments":{}}});
        let batch = scope.spawn(move || post(0, None, json!([ping(30), call(json!(32)), unsound])));
        wait_stuck(&state, 5);
        for (n, id) in [(6, 30), (7, 31)] {
            let other = start(Some(&two), json!(id), n);
            post(0, None, cancel(json!(id)));
            let since = std::time::Instant::now();
            while !other.is_finished() && since.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(5));
            }
            let reached = other.is_finished();
            post(0, Some(&two), cancel(json!(id)));
            assert!(reached, "{id} 被还没完的那一批挡住了");
            assert_eq!(other.join().unwrap().status, 202);
        }
        post(0, None, cancel(json!(32)));
        let replies: Value = serde_json::from_str(&batch.join().unwrap().body).unwrap();
        assert_eq!(replies.as_array().unwrap().len(), 2, "{replies}");
    });
    assert_eq!(std::fs::read_to_string(state.paths.root.join("stuck")).unwrap().lines().count(), 7, "排着时就取消的没开始");
}
