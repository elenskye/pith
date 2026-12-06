//! 「像不像密钥」只写这一处（2.0.0 第 6 期收尾）：命令的环境（`sandbox`）、命令的输出（`spill`）、提议的技能（`skills`）都用。
//! 源自 Peck 的 `skill_propose.rs` 和 `harness/spill.rs`。规则是「常见的写法」，认不全：挡得住的照样靠沙箱挡读凭据文件。
//!
//! - [`name_is_secret`]：变量名像 Key、令牌、密码（不带进命令的环境）；
//! - [`redact`]：一段输出里像密钥的值换成 `***`（进上下文、落盘之前）；
//! - [`secret_lines`]：哪几行像带着密钥（技能存不进去）。

use std::sync::OnceLock;

use regex::{Captures, Regex};

/// 一眼认得出的令牌开头（后面要跟着够长的一串）
const PREFIXES: [&str; 19] = [
    "sk-", "sk_live_", "sk_test_", "rk_live_", "pk_live_", "ghp_", "gho_", "ghs_", "ghu_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "xoxa-", "AKIA", "ASIA", "AIza", "hf_", "tvly-",
];

/// 名字像 Key、令牌、密码的环境变量；`SSH_AUTH_SOCK` 和 `PITH_` 开头的也算
pub fn name_is_secret(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    if n == "SSH_AUTH_SOCK" || n == "SSH_AGENT_PID" || n.starts_with("PITH_") {
        return true;
    }
    ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD", "CREDENTIAL", "_AUTH", "AUTH_", "COOKIE", "SESSION", "PRIVATE", "DATABASE_URL", "REDIS_URL", "MONGODB_URI", "MONGO_URL", "AMQP_URL"]
        .iter()
        .any(|w| n.contains(w))
        || ["_PASS", "_PAT", "_DSN", "_PWD"].iter().any(|w| n.ends_with(w))
}

/// 值本身像密钥（名字看不出的：`postgres://user:pass@host`、`sk-…`）
pub fn value_is_secret(value: &str) -> bool {
    redact(value) != value
}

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

fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+')
}

/// 这一行像带着真的密钥（比 [`redact`] 严：占位的、太短的不算，免得好好的技能存不进去）
fn secret_in(line: &str) -> bool {
    if line.contains("-----BEGIN") && line.contains("PRIVATE KEY") {
        return true;
    }
    let r = rules();
    if r.jwt.is_match(line) || r.url.captures(line).is_some_and(|c| c[3].len() >= 6 && !c[3].starts_with('$') && !c[3].starts_with('<') && !c[3].contains("***")) {
        return true;
    }
    let tokens: Vec<&str> = line.split(|c: char| !token_char(c)).filter(|t| !t.is_empty()).collect();
    for t in &tokens {
        for p in PREFIXES {
            if let Some(rest) = t.strip_prefix(p)
                && rest.len() >= 16
                && rest.chars().any(|c| c.is_ascii_digit())
            {
                return true;
            }
        }
        // 32 个字符以上、大小写字母和数字都有好几个的长串：多半是随机生成的密钥
        if t.len() >= 32 {
            let upper = t.chars().filter(char::is_ascii_uppercase).count();
            let lower = t.chars().filter(char::is_ascii_lowercase).count();
            let digit = t.chars().filter(char::is_ascii_digit).count();
            if upper >= 3 && lower >= 3 && digit >= 3 && t.matches('_').count() <= 1 {
                return true;
            }
        }
    }
    // `api_key = …`、`password: …` 后面跟着像真值的（不是 <占位>、${变量}）
    let lower = line.to_ascii_lowercase();
    for key in ["api_key", "apikey", "api-key", "secret", "token", "password", "passwd", "access_key", "private_key"] {
        let Some(at) = lower.find(key) else { continue };
        let rest = &line[at + key.len()..];
        let Some(sep) = rest.find(['=', ':']) else { continue };
        if rest[..sep].chars().any(|c| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ' ' | '"' | '\''))) {
            continue;
        }
        let value = rest[sep + 1..].trim().trim_matches(['"', '\'', '`']);
        let value: String = value.chars().take_while(|c| token_char(*c) || matches!(c, '.' | '/')).collect();
        let placeholder = value.contains("xxx") || value.contains("***") || value.starts_with("your") || value.starts_with('$') || value.is_empty();
        if !placeholder && value.len() >= 12 && value.chars().any(|c| c.is_ascii_digit()) && value.chars().any(|c| c.is_ascii_alphabetic()) {
            return true;
        }
    }
    false
}

/// 哪几行像带着密钥（行号从 1 起）
pub fn secret_lines(text: &str) -> Vec<usize> {
    text.lines().enumerate().filter(|(_, l)| secret_in(l)).map(|(i, _)| i + 1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_look_like_secrets() {
        for k in ["OPENAI_API_KEY", "GITHUB_TOKEN", "AWS_SECRET_ACCESS_KEY", "DB_PASSWORD", "NPM_AUTH_TOKEN", "SMTP_PASS", "GH_PAT", "SENTRY_DSN", "DATABASE_URL", "REDIS_URL", "MYSQL_PWD", "SSH_AUTH_SOCK", "PITH_DATA_DIR"] {
            assert!(name_is_secret(k), "{k}");
        }
        for k in ["PATH", "HOME", "LANG", "NVM_DIR", "CONDA_PREFIX", "MANPATH"] {
            assert!(!name_is_secret(k), "{k}");
        }
        assert!(value_is_secret("postgres://app:hunter2secret@db.internal/x") && !value_is_secret("/usr/local/bin:/usr/bin"));
    }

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

    #[test]
    fn skill_lines_with_real_secrets_are_found() {
        assert_eq!(secret_lines("api_key = sk-abcdef1234567890abcdef12\n正文\ntoken: ghp_ABCdef123456789012345678"), vec![1, 3]);
        assert!(secret_lines("api_key = <你的 key>\npassword: ${DB_PASSWORD}\n从钥匙串读 token").is_empty());
    }
}
