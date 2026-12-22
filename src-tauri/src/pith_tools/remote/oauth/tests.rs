use super::*;

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

fn register(a: &mut Auth, uri: &str) -> (u16, Value) {
    a.register(
        &serde_json::to_vec(&json!({
            "client_name": "某客户端",
            "redirect_uris": [uri],
            "token_endpoint_auth_method": "none"
        }))
        .unwrap(),
    )
}

fn request(a: &mut Auth, client: &Value) -> Result<Waiting, (u16, &'static str)> {
    a.authorize(&format!("client_id={}&code_challenge={CHALLENGE}&code_challenge_method=S256&response_type=code&state=s%2B1", client["client_id"].as_str().unwrap()))
}

fn exchange(a: &mut Auth, client: &Value, code: &str, verifier: &str) -> (u16, Value) {
    a.token(
        format!(
            "grant_type=authorization_code&client_id={}&code={code}&code_verifier={verifier}",
            client["client_id"].as_str().unwrap()
        )
        .as_bytes(),
    )
}

fn refresh(a: &mut Auth, token: &Value) -> (u16, Value) {
    a.token(
        format!(
            "grant_type=refresh_token&refresh_token={}",
            token["refresh_token"].as_str().unwrap()
        )
        .as_bytes(),
    )
}

fn sign_in(a: &mut Auth) -> (Value, String) {
    a.open().unwrap();
    let (status, client) = register(a, "https://claude.ai/callback");
    assert_eq!(status, 201);
    let wait = request(a, &client).ok().unwrap();
    assert!(a.answer(&wait.id, true));
    let response = a.status(&wait.id, Some(&wait.cookie));
    let to = Url::parse(response["to"].as_str().unwrap()).unwrap();
    let fields = form(to.query().unwrap());
    assert_eq!(fields["state"], "s+1");
    (client, fields["code"].clone())
}

#[test]
fn window_budget_and_one_authorization() {
    let mut a = Auth::new(Saved::default(), false);
    assert_eq!(register(&mut a, "https://claude.ai/callback").0, 403);
    assert!(matches!(a.authorize(""), Err((403, _))));
    assert_eq!(a.saved, Saved::default());
    assert!(a.asks().is_empty());
    let pair = a.open().unwrap();
    let client = register(&mut a, "https://claude.ai/callback").1;
    for _ in 0..2 {
        assert_eq!(register(&mut a, "https://claude.ai/callback").0, 201);
    }
    assert_eq!(register(&mut a, "https://claude.ai/callback").0, 403);
    let waiting = request(&mut a, &client).ok().unwrap();
    assert_eq!(waiting.pair, pair.code);
    assert_eq!(a.asks()[0].pair, pair.code);
    assert_eq!(a.asks()[0].family, Family::Claude);
    assert!(a.pair().is_none());
    assert!(matches!(request(&mut a, &client), Err((403, _))));
    assert_eq!(a.status(&waiting.id, Some("bad"))["state"], "gone");
    assert_eq!(
        a.status(&waiting.id, Some(&waiting.cookie))["state"],
        "wait"
    );
    assert!(a.answer(&waiting.id, false));
    let reply = a.status(&waiting.id, Some(&waiting.cookie));
    assert!(
        reply["to"]
            .as_str()
            .unwrap()
            .ends_with("error=access_denied&state=s%2B1")
    );
    assert!(a.asks().is_empty());
    assert_eq!(
        a.status(&waiting.id, Some(&waiting.cookie))["state"],
        "gone"
    );
}

#[test]
fn redirect_allowlist_and_public_clients_only() {
    for (uri, family) in [
        ("https://claude.ai/callback", Family::Claude),
        ("https://claude.com", Family::Claude),
        ("https://chatgpt.com/callback", Family::ChatGpt),
        ("https://agent.meta.ai/callback", Family::Muse),
    ] {
        assert_eq!(callback(uri, false), Some(family));
        assert_eq!(callback(uri, true), Some(family));
    }
    for bad in [
        "https://example.org/cb",
        "https://www.claude.ai/cb",
        "https://claude.ai:443/",
        "https://claude.ai.attacker.org",
        "https://user:pass@claude.ai/cb",
        "https://claude.ai/cb#",
        "https://claude.ai\\@elsewhere",
        "http://claude.ai",
        "http://localhost:1212",
        "http://127.0.0.1",
        "http://127.0.0.1:0",
        "http://127.0.0.1:65536",
    ] {
        assert_eq!(callback(bad, false), None, "{bad}");
        assert_eq!(callback(bad, true), None, "{bad}");
    }
    assert_eq!(callback("http://127.0.0.1:12345/cb", false), None);
    assert_eq!(
        callback("http://127.0.0.1:12345/cb", true),
        Some(Family::Other)
    );
    let mut a = Auth::new(Saved::default(), true);
    assert_eq!(a.register(br#"{"redirect_uris":["https://claude.ai/cb"],"token_endpoint_auth_method":"client_secret_basic"}"#).0, 400);
    assert_eq!(register(&mut a, "http://127.0.0.1:12345/cb").0, 201);
}

#[test]
fn code_is_pkce_bound_expires_and_is_single_use() {
    assert_eq!(s256(VERIFIER), CHALLENGE);
    let mut a = Auth::new(Saved::default(), false);
    let (client, code) = sign_in(&mut a);
    assert_eq!(exchange(&mut a, &client, &code, "wrong").0, 400);
    assert_eq!(exchange(&mut a, &client, &code, VERIFIER).0, 200);
    assert_eq!(exchange(&mut a, &client, &code, VERIFIER).0, 400);
    let (client, code) = sign_in(&mut a);
    a.codes.get_mut(&hash(&code)).unwrap().0 -= CODE_LIFE;
    a.expire();
    assert_eq!(exchange(&mut a, &client, &code, VERIFIER).0, 400);
}

#[test]
fn refresh_rotates_and_reuse_revokes_the_grant() {
    let mut a = Auth::new(Saved::default(), false);
    let (client, code) = sign_in(&mut a);
    let (status, first) = exchange(&mut a, &client, &code, VERIFIER);
    assert_eq!(status, 200);
    let (status, next) = refresh(&mut a, &first);
    assert_eq!(status, 200);
    assert_ne!(first["refresh_token"], next["refresh_token"]);
    assert!(a.check(first["access_token"].as_str().unwrap()).is_none());
    assert!(a.check(next["access_token"].as_str().unwrap()).is_some());
    assert_eq!(refresh(&mut a, &first).0, 400);
    assert!(a.saved.grants.is_empty());
    assert!(a.check(next["access_token"].as_str().unwrap()).is_none());
    assert_eq!(refresh(&mut a, &next).0, 400);
}

#[test]
fn window_approval_access_and_grants_expire() {
    let mut a = Auth::new(Saved::default(), false);
    a.open().unwrap();
    a.window.as_mut().unwrap().until -= WINDOW;
    a.expire();
    assert_eq!(register(&mut a, "https://claude.ai").0, 403);
    a.open().unwrap();
    let (_, client) = register(&mut a, "https://claude.ai");
    let pending = request(&mut a, &client).ok().unwrap();
    a.pending.get_mut(&pending.id).unwrap().until -= WAIT;
    a.expire();
    assert!(!a.answer(&pending.id, true));
    assert_eq!(
        a.status(&pending.id, Some(&pending.cookie))["state"],
        "gone"
    );
    for (idle, life) in [(IDLE, 0), (0, LIFE)] {
        let (client, code) = sign_in(&mut a);
        let (_, tokens) = exchange(&mut a, &client, &code, VERIFIER);
        let token = tokens["access_token"].as_str().unwrap();
        assert!(a.check(token).is_some());
        a.access.get_mut(&hash(token)).unwrap().until -= ACCESS_LIFE;
        a.expire();
        assert!(a.check(token).is_none());
        assert_eq!(refresh(&mut a, &tokens).0, 200);
        let g = a.saved.grants.last_mut().unwrap();
        g.used -= idle;
        g.at -= life;
        a.expire();
        assert!(a.saved.grants.is_empty());
        assert!(a.access.is_empty());
    }
}

#[test]
fn sign_in_and_token_rates_are_separate_and_registration_is_capped() {
    let mut a = Auth::new(Saved::default(), true);
    for _ in 0..PER_MINUTE {
        assert_eq!(register(&mut a, "https://claude.ai").0, 201);
    }
    assert_eq!(a.saved.clients.len(), CLIENTS);
    assert!(matches!(a.authorize(""), Err((429, _))));
    // 登记刷满了，换令牌、刷新照常（认不出的请求走自己那只桶）
    for _ in 0..BAD_PER_MINUTE {
        assert_eq!(a.token(b"").0, 400);
    }
    assert_eq!(a.token(b"").0, 429);
    for h in &mut a.hits {
        *h -= Duration::from_secs(60);
    }
    assert_eq!(register(&mut a, "https://claude.ai").0, 201);
    assert_eq!(a.token(b"").0, 429);
}

/// `/token` 先认再扣：乱发的、乱猜的只占自己那只更紧的桶（满了照样 429），已连上的客户端刷新照常；
/// 认得出的请求仍受原来的每分钟上限
#[test]
fn junk_token_requests_do_not_starve_real_refreshes() {
    let mut a = Auth::new(Saved::default(), false);
    let (client, code) = sign_in(&mut a);
    let (status, mut token) = exchange(&mut a, &client, &code, VERIFIER);
    assert_eq!(status, 200);
    let junk: [&[u8]; 4] = [b"", b"grant_type=password", b"grant_type=refresh_token&refresh_token=guess", b"grant_type=authorization_code&code=guess&code_verifier=x"];
    for i in 0..BAD_PER_MINUTE {
        assert_eq!(a.token(junk[i % junk.len()]).0, 400);
    }
    for body in junk {
        assert_eq!(a.token(body).0, 429, "乱发的自己也限流");
    }
    // 正常客户端的刷新照常，直到它自己的每分钟上限（换令牌用掉了一次）
    for _ in 1..PER_MINUTE {
        let (status, next) = refresh(&mut a, &token);
        assert_eq!(status, 200);
        token = next;
    }
    assert_eq!(refresh(&mut a, &token).0, 429);
}

#[test]
fn trial_pairs_automatically_and_only_refresh_hashes_survive_a_restart() {
    let mut a = Auth::new(Saved::default(), true);
    let (status, client) = register(&mut a, "http://127.0.0.1:12345/callback");
    assert_eq!(status, 201);
    let waiting = request(&mut a, &client).ok().unwrap();
    assert!(waiting.ask.is_none());
    assert!(a.asks().is_empty());
    let reply = a.status(&waiting.id, Some(&waiting.cookie));
    let to = Url::parse(reply["to"].as_str().unwrap()).unwrap();
    let fields = form(to.query().unwrap());
    let (status, first) = exchange(&mut a, &client, &fields["code"], VERIFIER);
    assert_eq!(status, 200);
    let (status, next) = refresh(&mut a, &first);
    assert_eq!(status, 200);

    let json = serde_json::to_string(&a.saved).unwrap();
    for tokens in [&first, &next] {
        assert!(!json.contains(tokens["access_token"].as_str().unwrap()));
        assert!(!json.contains(tokens["refresh_token"].as_str().unwrap()));
    }
    let restored: Saved = serde_json::from_str(&json).unwrap();
    assert_eq!(restored, a.saved);
    assert_eq!(restored.grants[0].family, Family::Other);
    let mut restarted = Auth::new(restored, true);
    assert!(
        restarted
            .check(next["access_token"].as_str().unwrap())
            .is_none()
    );
    assert_eq!(refresh(&mut restarted, &next).0, 200);
}

/// 配对码等多久只在后端定一处，界面的倒计时从交回的 `seconds` 取
#[test]
fn pair_reports_its_own_wait() {
    let mut a = Auth::new(Saved::default(), false);
    let before = now();
    let pair = a.open().unwrap();
    assert_eq!(pair.seconds, WINDOW.as_secs() as i64);
    assert!((before + pair.seconds..=now() + pair.seconds).contains(&pair.until));
    assert_eq!(serde_json::to_value(&pair).unwrap()["seconds"], json!(WINDOW.as_secs()));
}

const GEMINI: &str = "https://oauth-redirect.googleusercontent.com/r/user_bound_custom-mcp-0a1b";

#[test]
fn gemini_redirects_are_exact() {
    for host in ["oauth-redirect", "oauth-redirect-sandbox", "oauth-redirect-test"] {
        for kind in ["r", "a"] {
            let uri = format!("https://{host}.googleusercontent.com/{kind}/user_bound_custom-mcp-0a1b");
            assert_eq!(callback(&uri, false), Some(Family::Gemini), "{uri}");
        }
    }
    for bad in [
        "https://oauth-redirect.googleusercontent.com",
        "https://oauth-redirect.googleusercontent.com/r/",
        "https://oauth-redirect.googleusercontent.com/x/id",
        "https://oauth-redirect.googleusercontent.com/r/id/more",
        "https://oauth-redirect.googleusercontent.com/r/../x",
        "https://oauth-redirect.googleusercontent.com/r/%2e%2e",
        "https://oauth-redirect.googleusercontent.com/r/id?x=1",
        "https://oauth-redirect.googleusercontent.com:443/r/id",
        "https://evil.googleusercontent.com/r/id",
        "https://oauth-redirect.googleusercontent.com.attacker.org/r/id",
        "http://oauth-redirect.googleusercontent.com/r/id",
    ] {
        assert_eq!(callback(bad, false), None, "{bad}");
    }
}

/// Gemini：六个回跳一起登记、要密钥的方式也收（回公开客户端），刷新交回同一枚、反复用不作废
#[test]
fn gemini_signs_in_and_keeps_its_refresh_token() {
    let mut a = Auth::new(Saved::default(), false);
    a.open().unwrap();
    let uris: Vec<String> = ["", "-sandbox", "-test"]
        .iter()
        .flat_map(|h| ["r", "a"].map(|k| format!("https://oauth-redirect{h}.googleusercontent.com/{k}/user_bound_custom-mcp-0a1b")))
        .collect();
    let body = |uris: &[String]| {
        serde_json::to_vec(&json!({ "client_name": "Gemini", "redirect_uris": uris, "token_endpoint_auth_method": "client_secret_post" })).unwrap()
    };
    let mut mixed = uris.clone();
    mixed.push("https://claude.ai/cb".into());
    assert_eq!(a.register(&body(&mixed)).0, 400);
    let (status, client) = a.register(&body(&uris));
    assert_eq!(status, 201);
    assert_eq!(client["token_endpoint_auth_method"], "none");
    assert!(client.get("client_secret").is_none());
    let id = client["client_id"].as_str().unwrap();
    let wait = a
        .authorize(&format!("client_id={id}&redirect_uri={GEMINI}&code_challenge={CHALLENGE}&code_challenge_method=S256&response_type=code&state=s"))
        .ok()
        .unwrap();
    assert_eq!(wait.ask.as_ref().unwrap().family, Family::Gemini);
    assert!(a.answer(&wait.id, true));
    let to = a.status(&wait.id, Some(&wait.cookie))["to"].as_str().unwrap().to_owned();
    assert!(to.starts_with(GEMINI));
    let code = form(Url::parse(&to).unwrap().query().unwrap())["code"].clone();
    let (status, first) = a.token(
        format!("grant_type=authorization_code&client_id={id}&code={code}&code_verifier={VERIFIER}&redirect_uri={GEMINI}").as_bytes(),
    );
    assert_eq!(status, 200);
    let mut last = first.clone();
    for _ in 0..3 {
        let (status, next) = refresh(&mut a, &first);
        assert_eq!(status, 200);
        assert_eq!(next["refresh_token"], first["refresh_token"]);
        assert!(a.check(last["access_token"].as_str().unwrap()).is_none());
        last = next;
    }
    let (_, tool) = a.check(last["access_token"].as_str().unwrap()).unwrap();
    assert_eq!(tool.family, Family::Gemini);
    let grant = a.saved.grants[0].id.clone();
    a.revoke(&grant);
    assert_eq!(refresh(&mut a, &first).0, 400);
}
