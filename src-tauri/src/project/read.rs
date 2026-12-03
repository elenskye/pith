//! 项目里的只读工具（2.0.0 第 3 期，`decisions/0055`）：`list_directory`、`read_file`、`find_files`、`search_text`。
//! 源自 Peck 的 `harness/tools/fs.rs`（读的那一半）和 `search.rs`，照 Pith 改写：没有落盘、没有图，范围是项目的文件夹。
//!
//! - 路径：主文件夹里的写相对路径，挂的文件夹写完整路径；一律先走到真身（`canonicalize`），不在项目的文件夹里的不认——
//!   `..`、绝对路径、跟着软链接走出去的都读不了。遍历不跟软链接（`ignore` 的默认），守 `.gitignore`，不进 `.git`。
//! - 读过的文件记一笔（大小、修改时间、SHA-256），`handoff_write` 换 `HANDOFF.md` 前看这一回读过没有、读过以后变没变。

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use grep_regex::RegexMatcherBuilder;
use grep_searcher::{BinaryDetection, Searcher, SearcherBuilder, Sink, SinkContext, SinkContextKind, SinkMatch};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::store::Project;

pub const LIST_LIMIT: usize = 300;
pub const READ_LINES: usize = 2000;
pub const READ_BYTES: usize = 50 * 1024;
pub const LINE_CHARS: usize = 2000;
pub const FIND_LIMIT: usize = 100;
pub const SEARCH_MAX: usize = 100;
const SEARCH_LINE_CHARS: usize = 400;
/// 超过这么大的不整个读进内存：边读边数行，只留要的那一段（也不记「读过」）
pub const WHOLE_FILE: u64 = 8 * 1024 * 1024;

/// 读过的一份：读的时候它的样子
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub size: u64,
    pub sha256: String,
}

impl Mark {
    pub fn of_bytes(bytes: &[u8]) -> Mark {
        Mark { size: bytes.len() as u64, sha256: Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect() }
    }

    /// 磁盘上现在的样子（读不了是 None）
    pub fn now(path: &Path) -> Option<Mark> {
        std::fs::read(path).ok().map(|b| Mark::of_bytes(&b))
    }
}

/// 一段对话能碰的项目文件夹：主文件夹（第一个）和挂的文件夹，都是真身；外加这一回读过的
pub struct Files {
    pub root: PathBuf,
    /// （真身, 能不能改）；第一个是主文件夹
    pub folders: Vec<(PathBuf, bool)>,
    reads: Arc<Mutex<HashMap<PathBuf, Mark>>>,
    /// 划给「工」的几块（2.0.0 第 7 期，真身）：不是空的就只能写这几块里面
    pub only: Vec<PathBuf>,
}

impl Files {
    /// 主文件夹不在了：说一句（挂的文件夹不在了的跳过）
    pub fn of(p: &Project) -> Result<Files, String> {
        let root = Path::new(&p.root).canonicalize().map_err(|_| format!("项目「{}」的主文件夹 {} 不在了。", p.name, p.root))?;
        let mut folders = vec![(root.clone(), true)];
        folders.extend(p.folders.iter().filter_map(|f| {
            Path::new(&f.path)
                .canonicalize()
                .ok()
                .map(|x| (x, f.writable))
        }));
        Ok(Files::new(folders))
    }

    /// 已经是真身的文件夹（第一个是主文件夹）
    pub fn new(folders: Vec<(PathBuf, bool)>) -> Files {
        let root = folders.first().map(|f| f.0.clone()).unwrap_or_default();
        Files {
            root,
            folders,
            reads: Arc::new(Mutex::new(HashMap::new())),
            only: Vec::new(),
        }
    }

    /// 只能写这几块的一份（「工」用）：读过的记录和主对话共用
    pub fn with_only(&self, only: Vec<PathBuf>) -> Files {
        Files { root: self.root.clone(), folders: self.folders.clone(), reads: self.reads.clone(), only }
    }

    /// 在项目的哪个文件夹里（真身）
    pub fn inside(&self, real: &Path) -> bool {
        self.folders.iter().any(|(f, _)| real.starts_with(f))
    }

    /// 模型写的路径 → 真身（必须已经在、必须在项目的文件夹里）
    pub fn resolve(&self, raw: &str) -> Result<PathBuf, String> {
        let raw = raw.trim();
        let given = if raw.is_empty() || raw == "." {
            self.root.clone()
        } else if raw == "~" || raw.starts_with("~/") {
            super::home().join(raw.trim_start_matches('~').trim_start_matches('/'))
        } else {
            let p = Path::new(raw);
            if p.is_absolute() { p.to_path_buf() } else { self.root.join(p) }
        };
        let real = given.canonicalize().map_err(|_| format!("{raw} 不存在。"))?;
        if !self.inside(&real) {
            return Err(format!("{raw} 不在这个项目的文件夹里，读不了。"));
        }
        Ok(real)
    }

    /// 给模型看的路径：主文件夹里的写相对路径，挂的文件夹写完整路径
    pub fn rel(&self, p: &Path) -> String {
        match p.strip_prefix(&self.root) {
            Ok(r) if r.as_os_str().is_empty() => ".".into(),
            Ok(r) => r.to_string_lossy().into_owned(),
            Err(_) => p.to_string_lossy().into_owned(),
        }
    }

    pub fn remember(&self, real: &Path, bytes: &[u8]) {
        if let Ok(mut r) = self.reads.lock() {
            r.insert(real.to_path_buf(), Mark::of_bytes(bytes));
        }
    }

    /// 这一回读过它时的样子
    pub fn read_mark(&self, real: &Path) -> Option<Mark> {
        self.reads.lock().ok().and_then(|r| r.get(real).cloned())
    }
}

/// 四个只读工具按名字调
pub fn call(f: &Files, name: &str, input: &Value) -> Result<String, String> {
    match name {
        "list_directory" => list_directory(f, input),
        "read_file" => read_file(f, input),
        "find_files" => find_files(f, input),
        "search_text" => search_text(f, input),
        _ => Err(format!("没有叫 {name} 的工具。")),
    }
}

fn str_arg<'a>(input: &'a Value, k: &str) -> Option<&'a str> {
    input.get(k).and_then(Value::as_str)
}

fn u64_arg(input: &Value, k: &str) -> Option<u64> {
    input.get(k).and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))
}

/// 遍历：守 .gitignore（没有 git 也照读）、带藏起来的文件、不进 `.git`、不跟软链接
pub fn walker(base: &Path, depth: Option<usize>) -> ignore::WalkBuilder {
    let mut w = ignore::WalkBuilder::new(base);
    w.hidden(false).require_git(false).git_global(false).max_depth(depth).filter_entry(|e| e.file_name() != ".git").sort_by_file_name(|a, b| a.cmp(b));
    w
}

pub fn list_directory(f: &Files, input: &Value) -> Result<String, String> {
    let dir = f.resolve(str_arg(input, "path").unwrap_or("."))?;
    if !dir.is_dir() {
        return Err(format!("{} 不是文件夹，用 read_file 读。", f.rel(&dir)));
    }
    let depth = u64_arg(input, "depth").unwrap_or(1).clamp(1, 3) as usize;
    let mut lines = Vec::new();
    let mut more = 0usize;
    for entry in walker(&dir, Some(depth)).build().flatten() {
        if entry.depth() == 0 {
            continue;
        }
        if lines.len() >= LIST_LIMIT {
            more += 1;
            continue;
        }
        let t = entry.file_type();
        let mark = if t.is_some_and(|t| t.is_dir()) {
            "/"
        } else if t.is_some_and(|t| t.is_symlink()) {
            " →"
        } else {
            ""
        };
        lines.push(format!("{}{}{mark}", "  ".repeat(entry.depth() - 1), entry.file_name().to_string_lossy()));
    }
    let mut text = format!("{}/\n", f.rel(&dir));
    text.push_str(if lines.is_empty() { "（空的）" } else { "" });
    text.push_str(&lines.join("\n"));
    if more > 0 {
        let _ = write!(text, "\n（只列了前 {LIST_LIMIT} 条，还有 {more} 条没列；缩小 path 或减小 depth）");
    }
    Ok(text)
}

/// 一行的样子：太长的截断、写明
fn shown_line(line: &str, long: bool) -> String {
    if long || line.chars().count() > LINE_CHARS { format!("{}…（这一行太长，截断了）", line.chars().take(LINE_CHARS).collect::<String>()) } else { line.to_string() }
}

fn binary_note(f: &Files, file: &Path, size: u64) -> String {
    let how = if crate::engines::has("pdf_read") || crate::engines::has("word_read") { format!("PDF、Word、表格这类用引擎工具读（file 写「{}」）", f.rel(file)) } else { "这里读不了".into() };
    format!("{} 是二进制文件（{size} 字节），不显示内容；{how}。", f.rel(file))
}

pub fn read_file(f: &Files, input: &Value) -> Result<String, String> {
    let raw = str_arg(input, "path").filter(|p| !p.trim().is_empty()).ok_or("缺 path。")?;
    let file = f.resolve(raw)?;
    if file.is_dir() {
        return Err(format!("{} 是文件夹，用 list_directory 看。", f.rel(&file)));
    }
    let size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
    let start = u64_arg(input, "start_line").unwrap_or(1).max(1) as usize;
    let count = u64_arg(input, "line_count").unwrap_or(READ_LINES as u64).clamp(1, READ_LINES as u64) as usize;
    if size > WHOLE_FILE {
        return read_large(f, &file, size, start, count);
    }
    let bytes = std::fs::read(&file).map_err(|_| format!("读不到 {}（没权限）。", f.rel(&file)))?;
    if bytes.iter().take(8192).any(|b| *b == 0) {
        return Ok(binary_note(f, &file, bytes.len() as u64));
    }
    f.remember(&file, &bytes);
    let text = String::from_utf8_lossy(&bytes);
    let total = text.lines().count();
    if total == 0 {
        return Ok(format!("{} 是空文件。", f.rel(&file)));
    }
    if start > total {
        return Err(format!("{} 只有 {total} 行，第 {start} 行不存在。", f.rel(&file)));
    }
    let mut out = String::new();
    let mut last = start - 1;
    let mut cut = false;
    for (i, line) in text.lines().enumerate().skip(start - 1).take(count) {
        let row = format!("{:>6}\t{}\n", i + 1, shown_line(line, false));
        if out.len() + row.len() > READ_BYTES && last >= start {
            cut = true;
            break;
        }
        out.push_str(&row);
        last = i + 1;
    }
    if last < total {
        let _ = write!(out, "（共 {total} 行，{}只显示到第 {last} 行；下次从第 {} 行读）", if cut { "超过 50KB，" } else { "" }, last + 1);
    }
    Ok(out)
}

/// 大文件：一块块读、边读边数行，内存里只留要的那几行
fn read_large(f: &Files, file: &Path, size: u64, start: usize, count: usize) -> Result<String, String> {
    use std::io::{BufRead, BufReader};
    let cant = || format!("读不到 {}（没权限）。", f.rel(file));
    let mut reader = BufReader::with_capacity(64 * 1024, std::fs::File::open(file).map_err(|_| cant())?);
    if reader.fill_buf().map_err(|_| cant())?.iter().take(8192).any(|b| *b == 0) {
        return Ok(binary_note(f, file, size));
    }
    let keep = LINE_CHARS * 4;
    let (mut out, mut last, mut cut) = (String::new(), start - 1, false);
    let (mut idx, mut cur, mut long, mut last_byte) = (1usize, Vec::<u8>::new(), false, b'\n');
    let mut finish = |idx: usize, cur: &[u8], long: bool| {
        if cut || idx < start || idx >= start + count {
            return;
        }
        let text = String::from_utf8_lossy(cur);
        let row = format!("{idx:>6}\t{}\n", shown_line(text.strip_suffix('\r').unwrap_or(&text), long));
        if out.len() + row.len() > READ_BYTES && last >= start {
            cut = true;
            return;
        }
        out.push_str(&row);
        last = idx;
    };
    loop {
        let buf = reader.fill_buf().map_err(|_| cant())?;
        if buf.is_empty() {
            break;
        }
        let len = buf.len();
        for &b in buf {
            if b == b'\n' {
                finish(idx, &cur, long);
                cur.clear();
                long = false;
                idx += 1;
            } else if idx >= start && idx < start + count {
                if cur.len() < keep {
                    cur.push(b)
                } else {
                    long = true
                }
            }
        }
        last_byte = buf[len - 1];
        reader.consume(len);
    }
    let total = if last_byte == b'\n' {
        idx - 1
    } else {
        finish(idx, &cur, long);
        idx
    };
    if start > total {
        return Err(format!("{} 只有 {total} 行，第 {start} 行不存在。", f.rel(file)));
    }
    if last < total {
        let _ = write!(out, "（共 {total} 行，{}只显示到第 {last} 行；下次从第 {} 行读）", if cut { "超过 50KB，" } else { "" }, last + 1);
    }
    let _ = write!(out, "\n（文件有 {} MB，只读了这一段）", size.div_ceil(1024 * 1024));
    Ok(out)
}

fn glob_of(pattern: &str) -> Result<globset::GlobMatcher, String> {
    Ok(globset::GlobBuilder::new(pattern).literal_separator(pattern.contains('/')).build().map_err(|e| format!("{pattern} 不是合法的 glob：{e}"))?.compile_matcher())
}

pub fn find_files(f: &Files, input: &Value) -> Result<String, String> {
    let pattern = str_arg(input, "pattern").map(str::trim).filter(|p| !p.is_empty()).ok_or("缺 pattern。")?;
    let base = f.resolve(str_arg(input, "path").unwrap_or("."))?;
    let glob = glob_of(pattern)?;
    let mut found: Vec<(std::time::SystemTime, String)> = Vec::new();
    for entry in walker(&base, None).build().flatten() {
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let rel_base = entry.path().strip_prefix(&base).unwrap_or(entry.path());
        if glob.is_match(rel_base) || (!pattern.contains('/') && glob.is_match(entry.file_name())) {
            let mtime = entry.metadata().ok().and_then(|m| m.modified().ok()).unwrap_or(std::time::UNIX_EPOCH);
            found.push((mtime, f.rel(entry.path())));
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let total = found.len();
    if total == 0 {
        return Ok(format!("没找到匹配 {pattern} 的文件。"));
    }
    let mut text = found.iter().take(FIND_LIMIT).map(|(_, p)| p.as_str()).collect::<Vec<_>>().join("\n");
    if total > FIND_LIMIT {
        let _ = write!(text, "\n（共 {total} 个，只列了最新的 {FIND_LIMIT} 个）");
    }
    Ok(text)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Content,
    Files,
    Count,
}

/// 一个文件里的结果行：(行号, 是不是命中行, 内容)；`None` 是两组上下文之间的断开
struct Collect {
    rows: Vec<Option<(u64, bool, String)>>,
    matches: usize,
}

fn text_of(bytes: &[u8]) -> String {
    let s = String::from_utf8_lossy(bytes);
    let s = s.trim_end_matches(['\n', '\r']);
    if s.chars().count() > SEARCH_LINE_CHARS { format!("{}…", s.chars().take(SEARCH_LINE_CHARS).collect::<String>()) } else { s.to_string() }
}

impl Sink for Collect {
    type Error = std::io::Error;

    fn matched(&mut self, _: &Searcher, mat: &SinkMatch<'_>) -> Result<bool, Self::Error> {
        self.matches += 1;
        self.rows.push(Some((mat.line_number().unwrap_or(0), true, text_of(mat.bytes()))));
        Ok(true)
    }

    fn context(&mut self, _: &Searcher, ctx: &SinkContext<'_>) -> Result<bool, Self::Error> {
        if !matches!(ctx.kind(), SinkContextKind::Other) {
            self.rows.push(Some((ctx.line_number().unwrap_or(0), false, text_of(ctx.bytes()))));
        }
        Ok(true)
    }

    fn context_break(&mut self, _: &Searcher) -> Result<bool, Self::Error> {
        self.rows.push(None);
        Ok(true)
    }
}

pub fn search_text(f: &Files, input: &Value) -> Result<String, String> {
    let pattern = str_arg(input, "pattern").filter(|p| !p.is_empty()).ok_or("缺 pattern。")?;
    let base = f.resolve(str_arg(input, "path").unwrap_or("."))?;
    let regex = input.get("regex").and_then(Value::as_bool).unwrap_or(false);
    let mode = match str_arg(input, "mode").unwrap_or("content") {
        "files" | "files_with_matches" => Mode::Files,
        "count" => Mode::Count,
        _ => Mode::Content,
    };
    let context = u64_arg(input, "context").unwrap_or(0).min(10) as usize;
    let max = u64_arg(input, "max").unwrap_or(SEARCH_MAX as u64).clamp(1, 500) as usize;
    let offset = u64_arg(input, "offset").unwrap_or(0) as usize;
    let matcher = RegexMatcherBuilder::new().fixed_strings(!regex).case_insensitive(input.get("ignore_case").and_then(Value::as_bool).unwrap_or(false)).build(pattern).map_err(|e| format!("pattern 不是合法的正则：{e}"))?;
    let glob = match str_arg(input, "glob").map(str::trim).filter(|g| !g.is_empty()) {
        Some(g) => Some(glob_of(g)?),
        None => None,
    };
    let around = if mode == Mode::Content { context } else { 0 };
    let mut searcher = SearcherBuilder::new().line_number(true).binary_detection(BinaryDetection::quit(0)).before_context(around).after_context(around).build();
    // 结果一条一条排好（content：一行；files：一个文件；count：一个文件），再按 offset、max 截
    let mut results: Vec<String> = Vec::new();
    let (mut files_hit, mut total, mut more) = (0usize, 0usize, false);
    let stop_at = offset + max;
    let targets: Vec<PathBuf> = if base.is_file() { vec![base.clone()] } else { walker(&base, None).build().flatten().filter(|e| e.file_type().is_some_and(|t| t.is_file())).map(|e| e.into_path()).collect() };
    for path in targets {
        if let Some(g) = &glob {
            let rel = path.strip_prefix(&base).unwrap_or(&path);
            if !(g.is_match(rel) || path.file_name().is_some_and(|n| g.is_match(n))) {
                continue;
            }
        }
        if std::fs::metadata(&path).map(|m| m.len() > WHOLE_FILE).unwrap_or(true) {
            continue;
        }
        let mut sink = Collect { rows: Vec::new(), matches: 0 };
        if searcher.search_path(&matcher, &path, &mut sink).is_err() || sink.matches == 0 {
            continue;
        }
        files_hit += 1;
        total += sink.matches;
        let rel = f.rel(&path);
        match mode {
            Mode::Files => results.push(rel),
            Mode::Count => results.push(format!("{rel}:{}", sink.matches)),
            Mode::Content => {
                if context > 0 && results.last().is_some_and(|l| l != "--") {
                    results.push("--".into());
                }
                for row in sink.rows {
                    results.push(match row {
                        Some((n, true, text)) => format!("{rel}:{n}: {text}"),
                        Some((n, false, text)) => format!("{rel}-{n}- {text}"),
                        None => "--".into(),
                    });
                }
            }
        }
        if results.len() > stop_at + 50 {
            more = true;
            break;
        }
    }
    if results.is_empty() {
        return Ok(format!("没搜到「{pattern}」。"));
    }
    let shown: Vec<&String> = results.iter().skip(offset).take(max).collect();
    let mut text = shown.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n");
    let left = results.len().saturating_sub(offset + shown.len());
    if left > 0 || more {
        let _ = write!(text, "\n（还有{}结果没列；下次 offset 设 {}）", if more { "不少".to_string() } else { format!(" {left} 条") }, offset + shown.len());
    } else if mode == Mode::Content {
        let _ = write!(text, "\n（{files_hit} 个文件，{total} 处）");
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::temp_dir;
    use serde_json::json;

    /// 一个项目文件夹（`.gitignore` 挡掉 dist/），旁边一个项目外的文件夹，加两条往外指的软链接
    fn project(name: &str) -> (crate::db::tests::TempDir, Files, PathBuf) {
        let dir = temp_dir(name);
        let root = dir.canonicalize().unwrap().join("proj");
        let outside = dir.canonicalize().unwrap().join("secret");
        for (p, body) in [(".gitignore", "dist/\n"), ("src/App.tsx", "import x\n<h1>Todo</h1>\nconst a = 1\n"), ("src/b.ts", "// <h1> in a comment\nlet y = 2\n"), ("dist/App.js", "<h1>Todo</h1>\n"), ("HANDOFF.md", "# 交接\n\n下一步：做首页。\n")] {
            let f = root.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, body).unwrap();
        }
        std::fs::write(root.join("img.bin"), b"\0\0<h1>").unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("key.txt"), "<h1>外面的秘密</h1>\n").unwrap();
        std::os::unix::fs::symlink(outside.join("key.txt"), root.join("link.txt")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("linkdir")).unwrap();
        let p = Project {
            uid: "p".into(),
            name: "演示".into(),
            slug: "demo".into(),
            kind: None,
            root: root.to_string_lossy().into(),
            initialized: false,
            kbs: vec![],
            preset: None,
            suggest_handoff: true,
            folders: vec![],
            missing: false,
            created_at: String::new(),
            updated_at: String::new(),
        };
        (dir, Files::of(&p).unwrap(), outside)
    }

    #[test]
    fn nothing_outside_the_project_can_be_read() {
        let (_d, f, outside) = project("read-fence");
        let key = outside.join("key.txt");
        for bad in [key.to_string_lossy().into_owned(), "../secret/key.txt".into(), "src/../../secret/key.txt".into(), "link.txt".into(), "linkdir/key.txt".into(), "/etc/hosts".into(), "~/.zshrc".into()] {
            let e = read_file(&f, &json!({ "path": bad })).unwrap_err();
            assert!(e.contains("不在这个项目的文件夹里") || e.contains("不存在"), "{bad}: {e}");
            assert!(list_directory(&f, &json!({ "path": bad })).is_err(), "{bad}");
            assert!(search_text(&f, &json!({ "pattern": "秘密", "path": bad })).is_err(), "{bad}");
            assert!(find_files(&f, &json!({ "pattern": "*.txt", "path": bad })).is_err(), "{bad}");
        }
        // 遍历不跟软链接：搜、找、列都碰不到外面的字
        assert_eq!(search_text(&f, &json!({ "pattern": "秘密" })).unwrap(), "没搜到「秘密」。");
        assert!(find_files(&f, &json!({ "pattern": "key.txt" })).unwrap().starts_with("没找到"));
        let listed = list_directory(&f, &json!({ "depth": 3 })).unwrap();
        assert!(listed.contains("link.txt →") && listed.contains("linkdir →") && !listed.contains("key.txt"), "{listed}");
        // 项目里绕一圈回来的 .. 照样能读
        assert!(read_file(&f, &json!({ "path": "src/../HANDOFF.md" })).unwrap().contains("下一步"));
    }

    #[test]
    fn read_pages_lines_and_remembers_what_it_read() {
        let (_d, f, _) = project("read-file");
        let handoff = f.root.join("HANDOFF.md");
        assert_eq!(f.read_mark(&handoff), None);
        let t = read_file(&f, &json!({ "path": "HANDOFF.md" })).unwrap();
        assert_eq!(t, "     1\t# 交接\n     2\t\n     3\t下一步：做首页。\n");
        assert_eq!(f.read_mark(&handoff), Mark::now(&handoff), "记下读过的样子");
        let t = read_file(&f, &json!({ "path": "src/App.tsx", "start_line": 2, "line_count": 1 })).unwrap();
        assert!(t.starts_with("     2\t<h1>Todo</h1>") && t.contains("下次从第 3 行读"), "{t}");
        assert!(read_file(&f, &json!({ "path": "src/App.tsx", "start_line": 9 })).unwrap_err().contains("只有 3 行"));
        assert!(read_file(&f, &json!({ "path": "img.bin" })).unwrap().contains("二进制文件"));
        assert!(read_file(&f, &json!({ "path": "src" })).unwrap_err().contains("list_directory"));
        assert!(read_file(&f, &json!({ "path": "nope.md" })).unwrap_err().contains("不存在"));
    }

    #[test]
    fn list_and_find_respect_gitignore() {
        let (_d, f, _) = project("read-list");
        let t = list_directory(&f, &json!({ "depth": 2 })).unwrap();
        assert!(t.starts_with("./\n") && t.contains("src/\n  App.tsx") && !t.contains("dist") && !t.contains(".git/"), "{t}");
        assert_eq!(find_files(&f, &json!({ "pattern": "*.ts*" })).unwrap().lines().count(), 2);
        assert!(find_files(&f, &json!({ "pattern": "src/*.ts" })).unwrap().contains("src/b.ts"));
        assert!(find_files(&f, &json!({ "pattern": "[" })).unwrap_err().contains("glob"));
    }

    #[test]
    fn search_is_literal_by_default_with_modes_and_paging() {
        let (_d, f, _) = project("read-search");
        let r = search_text(&f, &json!({ "pattern": "<h1>" })).unwrap();
        assert!(r.contains("src/App.tsx:2: <h1>Todo</h1>") && r.contains("src/b.ts:1:") && !r.contains("dist/") && !r.contains("img.bin"), "{r}");
        assert!(r.contains("2 个文件，2 处"));
        assert!(search_text(&f, &json!({ "pattern": "a = .", "regex": true })).unwrap().contains("src/App.tsx:3: const a = 1"));
        assert!(search_text(&f, &json!({ "pattern": "a = ." })).unwrap().contains("没搜到"));
        assert_eq!(search_text(&f, &json!({ "pattern": "<h1>", "mode": "files" })).unwrap(), "src/App.tsx\nsrc/b.ts");
        assert_eq!(search_text(&f, &json!({ "pattern": "<h1>", "mode": "count", "glob": "*.tsx" })).unwrap(), "src/App.tsx:1");
        let r = search_text(&f, &json!({ "pattern": "Todo", "context": 1, "path": "src" })).unwrap();
        assert!(r.contains("src/App.tsx-1- import x") && r.contains("src/App.tsx-3- const a = 1"), "{r}");
        let r = search_text(&f, &json!({ "pattern": "<h1>", "max": 1 })).unwrap();
        assert!(r.starts_with("src/App.tsx:2:") && r.contains("offset 设 1"), "{r}");
        assert!(search_text(&f, &json!({ "pattern": "<h1>", "max": 1, "offset": 1 })).unwrap().starts_with("src/b.ts:1:"));
        assert!(search_text(&f, &json!({ "pattern": "todo", "ignore_case": true, "path": "src/App.tsx" })).unwrap().contains("App.tsx:2"));
        assert!(search_text(&f, &json!({ "pattern": "(", "regex": true })).unwrap_err().contains("正则"));
    }
}
