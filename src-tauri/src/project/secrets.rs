//! 遮住模型接口报错里像密钥的值。
//! 源自 Peck 的 `skill_propose.rs` 和 `harness/spill.rs`。规则是「常见的写法」，认不全。
//!
//! - [`redact`]：一段文字里像密钥的值换成 `***`；

use std::sync::OnceLock;

use regex::{Captures, Regex};

/// 一眼认得出的令牌开头（后面要跟着够长的一串）
const PREFIXES: [&str; 19] = [
    "sk-", "sk_live_", "sk_test_", "rk_live_", "pk_live_", "ghp_", "gho_", "ghs_", "ghu_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "xoxa-", "AKIA", "ASIA", "AIza", "hf_", "tvly-",
];

struct Rules {
    pem: Regex,
    assign: Regex,
    auth: Regex,
    url: Regex,
    jwt: Regex,
    token: Regex,
}

fn rules() -> &'static Rules {
    static R: OnceLock<Rules> = OnceLock::new();
    R.get_or_init(|| {
        let prefixes = PREFIXES.iter().map(|p| regex::escape(p)).collect::<Vec<_>>().join("|");
        Rules {
            pem: Regex::new(r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z ]*PRIVATE KEY-----|\z)").expect("正则"),
            // `KEY=…`、`token: …`、JSON 的 `"api_key": "…"`；值到空白、引号、逗号、分号为止
            assign: Regex::new(r#"(?i)\b([A-Z0-9_.\-]*(?:API[_\-]?KEY|ACCESS[_\-]?KEY|SECRET|TOKEN|PASSWORD|PASSWD|PRIVATE[_\-]?KEY|CREDENTIALS?)[A-Z0-9_.\-]*)(["']?\s*[=:]\s*["']?)([^\s"',;]+)"#).expect("正则"),
            auth: Regex::new(r"(?i)\b(Bearer|Basic)\s+[A-Za-z0-9._~+/=\-]{12,}").expect("正则"),
            url: Regex::new(r"([a-zA-Z][a-zA-Z0-9+.\-]*://)([^\s/:@]*):([^\s/@]+)@").expect("正则"),
            jwt: Regex::new(r"\beyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}").expect("正则"),
            token: Regex::new(&format!(r"\b(?:{prefixes})[A-Za-z0-9_\-]{{16,}}")).expect("正则"),
        }
    })
}

/// 名字里有 token、key，但后面跟的是数、开关、路径的：不是密钥（`max_tokens=4096`、`PASSWORD_MIN_LENGTH=8`、`TOKEN_FILE=…`）
fn plain_setting(name: &str, value: &str) -> bool {
    let n = name.to_ascii_uppercase();
    let v = value.trim_matches(|c| c == '"' || c == '\'');
    let tail = ["TOKENS", "_LENGTH", "_LEN", "_MIN", "_MAX", "_COUNT", "_LIMIT", "_TTL", "_EXPIRY", "_EXPIRES", "_EXPIRES_IN", "_FILE", "_PATH", "_DIR", "_NAME", "_TYPE", "_HEADER", "_ENDPOINT"];
    tail.iter().any(|t| n.ends_with(t))
        || v.len() < 6
        || v.chars().all(|c| c.is_ascii_digit() || c == '.')
        || matches!(v.to_ascii_lowercase().as_str(), "true" | "false" | "null" | "none" | "nil" | "yes" | "no" | "on" | "off" | "***")
        || v.starts_with('$')
        || v.starts_with('<')
}

/// 像密钥的值换成 `***`：`KEY=…`、JSON 的 `"token": "…"`、`Bearer …`、`Basic …`、网址里的 `user:pass@`、PEM 私钥、JWT、
/// `sk-…` `ghp_…` `AKIA…` `glpat-…` `AIza…` 这类开头的
pub fn redact(text: &str) -> String {
    let r = rules();
    let t = r.pem.replace_all(text, "-----BEGIN PRIVATE KEY-----***");
    let t = r.assign.replace_all(&t, |c: &Captures| {
        if plain_setting(&c[1], &c[3]) {
            c[0].to_string()
        } else {
            format!("{}{}***", &c[1], &c[2])
        }
    });
    let t = r.auth.replace_all(&t, "$1 ***");
    let t = r.url.replace_all(&t, "$1$2:***@");
    let t = r.jwt.replace_all(&t, "***");
    r.token.replace_all(&t, "***").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_masked_in_every_common_spelling() {
        let jwt = format!("eyJ{}.{}.{}", "hbGciOiJIUzI1NiJ9", "eyJzdWIiOiIxMjM0NTY3ODkwIn0", "SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV");
        let cases = [
            ("OPENAI_API_KEY=sk-abcdefghijklmnopqrstuv", "abcdefghijklmnopqrstuv"),
            ("Authorization: Bearer abcdefghijklmnop123", "abcdefghijklmnop123"),
            ("Authorization: Basic dXNlcjpwYXNzd29yZDEyMw==", "dXNlcjpwYXNzd29yZDEyMw"),
            ("ghp_ABCDEFGHIJKLMNOPQRSTU", "ABCDEFGHIJKLMNOPQRSTU"),
            (r#"{"api_key": "abc123def456ghi789"}"#, "abc123def456ghi789"),
            (r#"  "client_secret" : "s3cr3t-value-000""#, "s3cr3t-value-000"),
            ("aws_access_key_id = AKIAIOSFODNN7EXAMPLE1", "IOSFODNN7EXAMPLE1"),
            ("remote: https://someone:ghs_tok3nvalue@github.com/a/b.git", "ghs_tok3nvalue"),
            ("-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAA\n-----END OPENSSH PRIVATE KEY-----", "b3BlbnNzaC1rZXktdjEAAAAA"),
            ("glpat-abcdefghij0123456789", "abcdefghij0123456789"),
            ("key=AIzaSyA1234567890abcdefghijklmn", "SyA1234567890abcdefghijklmn"),
        ];
        for (text, secret) in cases {
            let out = redact(text);
            assert!(!out.contains(secret) && out.contains("***"), "{text} → {out}");
        }
        assert!(!redact(&format!("token {jwt} ok")).contains("SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV"));
    }

    #[test]
    fn ordinary_settings_are_left_alone() {
        for text in [
            "PATH=/usr/bin",
            "max_tokens=4096",
            "tokens: 1234",
            "PASSWORD_MIN_LENGTH=8",
            "TOKEN_FILE=/run/secrets/token",
            "use_token: true",
            "API_KEY=$OPENAI_API_KEY",
            "see https://example.com/a:b@c for details",
            "prompt_tokens: 12, completion_tokens: 30",
            "token: abc",
            "secret=no",
        ] {
            assert_eq!(redact(text), text);
        }
    }
}
