use super::*;
use crate::local::Mode;
use crate::pith_tools::tests::fixture;

#[test]
fn development_uses_the_local_port() {
    let remote = Remote::new("/nowhere".into());
    assert!(!remote.real);
    assert_eq!(remote.port, DEV_PORT);
}

#[test]
fn tunnel_pid_write_failure_is_reported() {
    let dir = crate::db::tests::temp_dir("remote-pid-write");
    std::fs::create_dir(dir.join(PID_FILE)).unwrap();
    let (_stop, stopped) = mpsc::channel();
    let status = Mutex::new(Status::Starting);
    let result = cloud_command("/bin/sleep", &["60"], &stopped, Some((&dir, &status)));
    assert!(result.err().unwrap().contains("隧道 PID 写不进去"));
}

#[test]
fn host_must_be_a_subdomain() {
    assert_eq!(
        clean_host(" https://MCP.Example.Com/ ").as_deref(),
        Some("mcp.example.com")
    );
    assert_eq!(
        clean_host("pith.example.co.uk").as_deref(),
        Some("pith.example.co.uk")
    );
    for bad in [
        "example.com",
        "example.co.uk",
        "www.example.com",
        "pith.example.com/x",
        "pith.example.com:443",
        "pith..example.com",
        "127.0.0.1",
        "foo@pith.example.com",
        "pith.example.com?a",
    ] {
        assert_eq!(clean_host(bad), None, "{bad}");
    }
}

#[test]
fn tunnel_name_commands_and_retries() {
    let url = origin_url(8775);
    assert_eq!(
        run_args(&url),
        [
            "tunnel",
            "--no-autoupdate",
            "run",
            "--url",
            "http://127.0.0.1:8775",
            "pith"
        ]
    );
    assert_eq!(
        tunnel_id(br#"[{"name":"pomelo","id":"other"}]"#).unwrap(),
        None
    );
    assert_eq!(
        tunnel_id(br#"[{"name":"pomelo","id":"other"},{"name":"pith","id":"mine"}]"#)
            .unwrap()
            .as_deref(),
        Some("mine")
    );
    assert!(tunnel_id(b"error").is_err());
    assert!(existing_route(
        "mcp-pith.elenskye.com already exists (mine.cfargotunnel.com)",
        DEFAULT_HOST,
        "mine"
    ));
    assert!(existing_route(
        "mcp-pith.elenskye.com is already configured to route to your tunnel tunnelID=mine",
        DEFAULT_HOST,
        "mine"
    ));
    assert!(!existing_route(
        "mcp-pith.elenskye.com already exists (other.cfargotunnel.com)",
        DEFAULT_HOST,
        "mine"
    ));
    assert!(!existing_route(
        "An A, AAAA, or CNAME record with that host already exists.",
        DEFAULT_HOST,
        "mine"
    ));
    let mut wait = 0;
    for expected in [5, 10, 20, 40, 80, 160, 300, 300] {
        wait = retry_after(wait);
        assert_eq!(wait, expected);
    }
}

#[test]
fn settings_default_on_and_old_ticket_cannot_restore_a_grant() {
    let (_dir, state) = fixture("remote-saver", Mode::Off);
    assert_eq!(prefs(&state).unwrap(), (true, DEFAULT_HOST.into()));
    state
        .with_db(|c| metadata::put_setting(c, ON, Some("0")))
        .unwrap();
    assert!(!prefs(&state).unwrap().0);
    let mut auth = Auth::new(Saved::default(), true);
    let (registration, client) =
        auth.register(br#"{"redirect_uris":["https://claude.ai/callback"]}"#);
    assert_eq!(registration, 201);
    let old = auth.saved.clone();
    let t = oauth::ticket();
    let mut saver = Saver::default();
    saver.save(&state, t, &old).unwrap();
    assert_eq!(load_auth(&state).unwrap(), old);
    assert!(client["client_id"].is_string());
    let new = Saved::default();
    saver.save(&state, oauth::ticket(), &new).unwrap();
    saver.save(&state, t, &old).unwrap();
    assert_eq!(load_auth(&state).unwrap(), new);
}
