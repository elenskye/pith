//! 长输出落盘（2.0.0 第 6 期，源自 Peck 的 `harness/spill.rs`）：超过 16 KB 的命令输出整份存进
//! `数据目录/runs/<对话 uid>/`，上下文里只留开头、结尾和路径（`read_file` 能读这一处）。成功时留开头 2 KB、结尾 6 KB；
//! 失败时错误多半在后面，留开头 1 KB、结尾 7 KB。存之前把像密钥的那几行遮掉。这一处不进每天的备份和整库导出。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

pub const INLINE_LIMIT: usize = 16 * 1024;

/// 这段对话落盘的地方
pub fn dir(data: &Path, conversation: &str) -> PathBuf {
    data.join("runs").join(conversation)
}

/// 前 `n` 个字节（不切坏字）
pub fn head(s: &str, n: usize) -> &str {
    if s.len() <= n {
        return s;
    }
    let mut i = n;
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    &s[..i]
}

/// 后 `n` 个字节（不切坏字）
pub fn tail(s: &str, n: usize) -> &str {
    if s.len() <= n {
        return s;
    }
    let mut i = s.len() - n;
    while !s.is_char_boundary(i) {
        i += 1;
    }
    &s[i..]
}

/// 像密钥的值：`KEY=…`、`token: …`、`Bearer …`、`sk-…` 这类，换成 `***`
pub fn redact(text: &str) -> String {
    use std::sync::OnceLock;
    static RE: OnceLock<[regex::Regex; 3]> = OnceLock::new();
    let re = RE.get_or_init(|| {
        [
            regex::Regex::new(r"(?i)\b([A-Z0-9_]*(?:API_?KEY|TOKEN|SECRET|PASSWORD|PASSWD)[A-Z0-9_]*)\s*[=:]\s*\S+").expect("正则"),
            regex::Regex::new(r"(?i)\bBearer\s+[A-Za-z0-9._\-]{12,}").expect("正则"),
            regex::Regex::new(r"\b(?:sk|pk|ghp|gho|github_pat|xox[abp])[-_][A-Za-z0-9_\-]{16,}").expect("正则"),
        ]
    });
    let a = re[0].replace_all(text, "$1=***");
    let b = re[1].replace_all(&a, "Bearer ***");
    re[2].replace_all(&b, "***").into_owned()
}

static COUNT: AtomicUsize = AtomicUsize::new(0);

/// 输出放进上下文的样子；太长就落盘。返回（给模型的文字，落盘的路径）
pub fn shape(dir: &Path, label: &str, full: &str, failed: bool) -> (String, Option<PathBuf>) {
    if full.len() <= INLINE_LIMIT {
        return (full.to_string(), None);
    }
    let (h, t) = if failed {
        (1024, 7 * 1024)
    } else {
        (2 * 1024, 6 * 1024)
    };
    let n = COUNT.fetch_add(1, Ordering::SeqCst) + 1;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let path = dir.join(format!("{stamp}-{n}-{label}.log"));
    let saved = std::fs::create_dir_all(dir)
        .and_then(|_| std::fs::write(&path, full))
        .is_ok();
    let kb = full.len().div_ceil(1024);
    let note = if saved {
        format!(
            "[输出共 {kb} KB，太长：完整的存在 {}（用 read_file 分段读）。下面是开头和结尾]",
            path.display()
        )
    } else {
        format!("[输出共 {kb} KB，太长，也没能存下来。下面是开头和结尾]")
    };
    (
        format!(
            "{note}\n{}\n…（中间省略）…\n{}",
            head(full, h),
            tail(full, t)
        ),
        saved.then_some(path),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_output_keeps_head_tail_and_the_whole_file() {
        let dir = crate::db::tests::temp_dir("spill");
        let short = "ok\n".repeat(10);
        assert_eq!(shape(&dir, "bash", &short, false), (short.clone(), None));
        let full: String = (0..5000).map(|i| format!("line {i:05}\n")).collect();
        let (text, path) = shape(&dir, "bash", &full, false);
        assert_eq!(std::fs::read_to_string(path.unwrap()).unwrap(), full);
        assert!(
            text.contains("line 00000")
                && text.contains("line 04999")
                && !text.contains("line 02500")
        );
        assert!(text.len() < 9 * 1024);
        let (failed, _) = shape(&dir, "bash", &full, true);
        let tail_lines = |t: &str| t.split("…（中间省略）…").nth(1).unwrap().lines().count();
        assert!(tail_lines(&failed) > tail_lines(&text));
    }

    #[test]
    fn secrets_are_masked() {
        let t = redact(
            "OPENAI_API_KEY=sk-abcdefghijklmnopqrstuv\nAuthorization: Bearer abcdefghijklmnop123\nghp_ABCDEFGHIJKLMNOPQRSTU\nPATH=/usr/bin",
        );
        assert!(
            !t.contains("abcdefghijklmnopqrstuv")
                && !t.contains("abcdefghijklmnop123")
                && !t.contains("ABCDEFGHIJKLMNOPQRSTU"),
            "{t}"
        );
        assert!(t.contains("PATH=/usr/bin"));
    }
}
