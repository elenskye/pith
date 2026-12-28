//! 云端的第二层核对：仓库里的检查器（src-tauri/src/lab）原样编，引擎换成 GTK 版 JavaScriptCore。由 scripts/lab-jsc.ts 拼好再编，不进 Pith。
//! `lab` 下面几份是从仓库拷来的；它们用到的 `common`、`notes`、`kb` 牵着整个 Pith，这里只留那几个小函数，写法照原来的。
//! 标准输入每行一份 `{"data": …, "spec": …, "canvas": …}`，每行回一份 `{"problems": …, "notices": …}`，没查成回 `{"refused": …}`。
#![allow(dead_code)]

mod lab {
    pub mod check;
    pub mod child;
    pub mod jsc;
    pub mod spec;
    pub mod svg;

    use sha2::{Digest, Sha256};

    pub const RUNNER: &str = include_str!("../../src/lab/runner.js");

    pub fn sha(parts: &[&str]) -> String {
        let mut hash = Sha256::new();
        for part in parts {
            hash.update((part.len() as u64).to_le_bytes());
            hash.update(part.as_bytes());
        }
        hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }

    /// 照 mod.rs 的 `said`、`examine`，不存记录
    pub fn examine(data: &str, spec: &str, canvas: &str) -> serde_json::Value {
        use check::{Problem, Report};
        let report = match spec::parse(spec) {
            Err(wrong) => Report {
                problems: wrong.into_iter().map(|w| Problem::spec(if w.at.is_empty() { w.message } else { format!("{}：{}", w.at, w.message) })).collect(),
                notices: Vec::new(),
            },
            Ok(spec) => match check::check(data.as_ref(), &spec, canvas, &false.into()) {
                Ok(verdict) => verdict.report,
                Err(e) => return serde_json::json!({ "refused": format!("{e:?}") }),
            },
        };
        serde_json::to_value(report).unwrap()
    }
}

mod common {
    const CROCKFORD: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

    pub fn is_uid(s: &str) -> bool {
        s.len() == 26 && s.bytes().all(|b| CROCKFORD.contains(&b))
    }

    /// 这里只当父子进程说话的记号
    pub fn new_uid() -> Result<String, String> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?;
        Ok(format!("lab-{}-{}", std::process::id(), now.as_nanos()))
    }
}

mod notes {
    pub mod markdown {
        /// 只数得出几处双链，目标是什么这里用不到
        pub fn wiki_links(text: &str) -> impl Iterator<Item = ()> {
            static LINK: std::sync::LazyLock<regex::Regex> =
                std::sync::LazyLock::new(|| regex::Regex::new(r"\[\[((?:[^\[\]|\r\n]|\[[^\[\]|\r\n]*\])+)(?:\|([^\]\r\n]*))?\]\]").unwrap());
            LINK.captures_iter(text).filter_map(|m| {
                let target = m.get(1)?.as_str().trim_start();
                let target = if m.get(2).is_some() { target.strip_suffix('\\').unwrap_or(target) } else { target };
                (!target.trim_end().is_empty()).then_some(())
            })
        }
    }
}

mod kb {
    pub mod cite {
        pub struct Handle(char, i64);

        impl Handle {
            pub fn parse(s: &str) -> Option<Handle> {
                let (k, n) = s.trim().split_at_checked(1)?;
                let n = n.parse().ok()?;
                match k {
                    "P" | "p" => Some(Handle('P', n)),
                    "W" | "w" => Some(Handle('W', n)),
                    _ => None,
                }
            }
        }

        impl std::fmt::Display for Handle {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "{}{}", self.0, self.1)
            }
        }
    }
}

fn main() {
    // 检查器起的子进程是这个程序自己
    if std::env::args().nth(1).as_deref() == Some("--lab-check") {
        return lab::child::main();
    }
    for line in std::io::stdin().lines() {
        let job: serde_json::Value = serde_json::from_str(&line.unwrap()).unwrap();
        let text = |key: &str| job[key].as_str().unwrap();
        println!("{}", lab::examine(text("data"), text("spec"), text("canvas")));
    }
}
