//! 项目里改文件（2.0.0 第 6 期，`decisions/0055`）：`write_file`、`write_patch`。源自 Peck 的 `harness/tools/fs.rs`（写的那一半）、
//! `patch.rs`，照 Pith 改写。GPT 用 `apply_patch`（`v4a`）代替 `write_patch`。
//!
//! - 只写项目里**能改的**文件夹（主文件夹、挂成能改的）；不写 `.git` 里面；路径先走到真身，软链接指出去的不认。
//! - `write_file` 换掉已有的文件之前，这段对话里必须读过它、读过以后它没变（`read::Files::read_mark`）。
//! - `write_patch` 一批要么全改、要么一处都不改：先在内存里全算好，再一起写（临时文件 + 改名，中途失败写回原样）。
//!   找不到原文时给最像的几行和空白差异；有几处时列行号。宽松匹配（行尾空白、中英文标点）也必须唯一，结果里写明。
//!   文件是 CRLF 换行的，换进去的字也转成 CRLF。
//! - 改之前拍「之前」的快照（调用方给的 `before_change`），改了都能撤销。换掉快照不拍的文件（被忽略的）时结果里说一句：撤销不回来。

use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;

use super::read::{Files, Mark};

pub const MAX_EDITS: usize = 50;
/// write_file 一次最多写这么多
pub const MAX_WRITE: usize = 4 * 1024 * 1024;

impl Files {
    /// 模型要写的路径 → 真身（文件可以还没有）。必须在能改的文件夹里、不在 `.git` 里；划了范围的（「工」）还要在范围里
    pub fn resolve_write(&self, raw: &str) -> Result<PathBuf, String> {
        let full = self.writable_area(raw)?;
        let raw = raw.trim();
        if self.folders.iter().any(|(f, _)| *f == full) || full.is_dir() {
            return Err(format!("{raw} 是文件夹，不是文件。"));
        }
        if !self.only.is_empty() && !self.only.iter().any(|o| full.starts_with(o)) {
            return Err(format!("{raw} 不在划给你的范围里，不能改。要改别处，在报告里说。"));
        }
        Ok(full)
    }

    /// 能改的一块（文件或文件夹，可以还没有；`.` 是主文件夹）→ 真身。划给「工」的范围先走这里
    pub fn writable_area(&self, raw: &str) -> Result<PathBuf, String> {
        let raw = raw.trim();
        if raw.is_empty() {
            return Err("path 是空的。".into());
        }
        if raw == "." {
            return Ok(self.root.clone());
        }
        let given = if raw == "~" || raw.starts_with("~/") {
            super::home().join(raw.trim_start_matches('~').trim_start_matches('/'))
        } else {
            let p = Path::new(raw);
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                self.root.join(p)
            }
        };
        if given
            .components()
            .any(|c| matches!(c, Component::ParentDir))
        {
            return Err(format!("{raw}：路径里不能有 ..。"));
        }
        // 走到已经在的那一层的真身，后面的照写
        let mut base = given.clone();
        let mut rest: Vec<std::ffi::OsString> = Vec::new();
        let real = loop {
            if let Ok(r) = base.canonicalize() {
                break r;
            }
            match (base.file_name().map(|n| n.to_os_string()), base.parent()) {
                (Some(n), Some(p)) => {
                    rest.push(n);
                    base = p.to_path_buf();
                }
                _ => return Err(format!("{raw} 不在这个项目的文件夹里。")),
            }
        };
        let full = rest.iter().rev().fold(real, |acc, n| acc.join(n));
        let Some((folder, writable)) = self
            .folders
            .iter()
            .filter(|(f, _)| full.starts_with(f))
            .max_by_key(|(f, _)| f.as_os_str().len())
        else {
            return Err(format!(
                "{raw} 不在这个项目的文件夹里。项目外的文件不直接改：把改好的内容写在回答里给站主看。"
            ));
        };
        if !writable {
            return Err(format!(
                "{raw} 在只读的文件夹 {} 里，不能改。",
                folder.display()
            ));
        }
        if full
            .strip_prefix(folder)
            .is_ok_and(|r| r.components().any(|c| c.as_os_str().eq_ignore_ascii_case(".git")))
        {
            return Err(
                "不改 .git 里面的东西：提交用 bash_run 跑 `git add`、`git commit`。".into(),
            );
        }
        Ok(full)
    }
}

fn line_of(text: &str, byte: usize) -> usize {
    text[..byte].matches('\n').count() + 1
}

/// 换掉了快照不拍的文件：接在结果后面的一句
pub fn unsnapped_note(f: &Files, changed: &[PathBuf]) -> String {
    let names: Vec<String> = changed.iter().filter(|p| f.unsnapped(p)).map(|p| f.rel(p)).collect();
    if names.is_empty() {
        return String::new();
    }
    format!("\n（{} 不在快照里（被忽略的）：这次改动撤销不回来。）", names.join("、"))
}

/// 整份都是 CRLF 换行（没有单独的 LF）
fn all_crlf(text: &str) -> bool {
    text.contains("\r\n") && !text.replace("\r\n", "").contains('\n')
}

/// 改动处前后 3 行（带行号）
fn excerpt(content: &str, start: usize, end: usize) -> String {
    let first = line_of(content, start);
    let last = line_of(content, end.max(start));
    let lines: Vec<&str> = content.lines().collect();
    let from = first.saturating_sub(3).max(1);
    let to = (last + 3).min(lines.len().max(1));
    let mut out = String::new();
    for n in from..=to {
        if let Some(l) = lines.get(n - 1) {
            let _ = writeln!(out, "{n:>6}\t{l}");
        }
    }
    out
}

pub fn write_file(f: &Files, input: &Value, before_change: &dyn Fn()) -> Result<String, String> {
    let raw = input
        .get("path")
        .and_then(Value::as_str)
        .ok_or("缺 path。")?;
    let content = input
        .get("content")
        .and_then(Value::as_str)
        .ok_or("缺 content（整份文件的内容）。")?;
    if content.len() > MAX_WRITE {
        return Err(format!(
            "一次最多写 {} MB；大文件分段生成，或者用 bash_run 跑脚本写。",
            MAX_WRITE / 1024 / 1024
        ));
    }
    let path = f.resolve_write(raw)?;
    let rel = f.rel(&path);
    let existed = path.exists();
    if existed {
        match f.read_mark(&path) {
            None => {
                return Err(format!(
                    "{rel} 已经有了：先用 read_file 读一遍再整个换；只改几处用 write_patch。"
                ));
            }
            Some(m) if Mark::now(&path).as_ref() != Some(&m) => {
                return Err(format!("{rel} 在你读过以后又变了：再读一遍再写。"));
            }
            _ => {}
        }
        if std::fs::read(&path).is_ok_and(|b| b == content.as_bytes()) {
            return Ok(format!("{rel} 本来就是这样，没有改。"));
        }
    }
    let note = if existed { unsnapped_note(f, std::slice::from_ref(&path)) } else { String::new() };
    before_change();
    commit(
        f,
        vec![(
            path.clone(),
            existed.then(|| std::fs::read(&path).unwrap_or_default()),
            content.as_bytes().to_vec(),
        )],
    )?;
    f.remember(&path, content.as_bytes());
    let lines = content.lines().count();
    Ok(if existed {
        format!("{rel} 整个换了（{lines} 行）。{note}")
    } else {
        format!("新建了 {rel}（{lines} 行）。")
    })
}

/// 宽松比较时当成一样的标点（全角 → 半角）
fn loose_char(c: char) -> Option<char> {
    Some(match c {
        '\r' => return None,
        '，' => ',',
        '。' => '.',
        '：' => ':',
        '；' => ';',
        '（' => '(',
        '）' => ')',
        '“' | '”' => '"',
        '‘' | '’' => '\'',
        '！' => '!',
        '？' => '?',
        '【' => '[',
        '】' => ']',
        '\u{3000}' => ' ',
        other => other,
    })
}

/// 宽松化后的文字，和每个字在原文里的字节范围
struct Loose {
    text: String,
    starts: Vec<usize>,
    spans: Vec<(usize, usize)>,
}

fn loosen(original: &str) -> Loose {
    let chars: Vec<(usize, char)> = original.char_indices().collect();
    let mut out = Loose {
        text: String::with_capacity(original.len()),
        starts: Vec::new(),
        spans: Vec::new(),
    };
    let mut i = 0;
    while i < chars.len() {
        let (at, c) = chars[i];
        // 行尾空白丢掉
        if matches!(c, ' ' | '\t' | '\u{3000}') {
            let mut j = i;
            while j < chars.len() && matches!(chars[j].1, ' ' | '\t' | '\u{3000}' | '\r') {
                j += 1;
            }
            if j == chars.len() || chars[j].1 == '\n' {
                i = j;
                continue;
            }
        }
        if let Some(mapped) = loose_char(c) {
            out.starts.push(out.text.len());
            out.text.push(mapped);
            out.spans.push((at, at + c.len_utf8()));
        }
        i += 1;
    }
    out
}

impl Loose {
    fn original_range(&self, pos: usize, len: usize) -> (usize, usize) {
        let first = self.starts.binary_search(&pos).unwrap_or_else(|i| i);
        let end = self
            .starts
            .binary_search(&(pos + len))
            .unwrap_or_else(|i| i);
        (self.spans[first].0, self.spans[end.saturating_sub(1)].1)
    }
}

fn exact_ranges(content: &str, old: &str) -> Vec<(usize, usize)> {
    content
        .match_indices(old)
        .map(|(i, m)| (i, i + m.len()))
        .collect()
}

fn loose_ranges(content: &str, old: &str) -> Vec<(usize, usize)> {
    let needle = loosen(old).text;
    if needle.trim().is_empty() {
        return vec![];
    }
    let hay = loosen(content);
    hay.text
        .match_indices(&needle)
        .map(|(pos, m)| hay.original_range(pos, m.len()))
        .collect()
}

/// 两行有多像（0–1）：相邻两个字的组合重合多少（Dice）
pub fn similarity(a: &str, b: &str) -> f32 {
    let pairs = |s: &str| -> Vec<(char, char)> {
        let c: Vec<char> = s.chars().collect();
        c.windows(2).map(|w| (w[0], w[1])).collect()
    };
    let (pa, mut pb) = (pairs(a), pairs(b));
    if pa.is_empty() || pb.is_empty() {
        return if a == b { 1.0 } else { 0.0 };
    }
    let total = (pa.len() + pb.len()) as f32;
    let mut hit = 0usize;
    for p in &pa {
        if let Some(i) = pb.iter().position(|q| q == p) {
            pb.swap_remove(i);
            hit += 1;
        }
    }
    2.0 * hit as f32 / total
}

fn visible(s: &str) -> String {
    s.replace('\t', "→").replace(' ', "·")
}

/// 找不到原文时：最像的几行
pub fn near_misses(content: &str, old: &str) -> String {
    let Some(probe) = old
        .lines()
        .map(str::trim_end)
        .find(|l| !l.trim().is_empty())
    else {
        return String::new();
    };
    let mut scored: Vec<(f32, usize, &str)> = content
        .lines()
        .enumerate()
        .take(20_000)
        .filter(|(_, l)| l.len() < 1000 && !l.trim().is_empty())
        .map(|(i, l)| (similarity(probe.trim(), l.trim()), i + 1, l))
        .filter(|(r, _, _)| *r >= 0.5)
        .collect();
    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.1.cmp(&b.1))
    });
    let mut out = String::new();
    for (_, n, line) in scored.into_iter().take(3) {
        let _ = write!(out, "\n  第 {n} 行：{}", line.trim_end());
        if line.trim() == probe.trim() && line.trim_end() != probe {
            let lead = |s: &str| s[..s.len() - s.trim_start().len()].to_string();
            let _ = write!(
                out,
                "\n    （只差空白：文件里是「{}」，你给的是「{}」）",
                visible(&lead(line)),
                visible(&lead(probe))
            );
        }
    }
    if out.is_empty() {
        String::new()
    } else {
        format!("\n最像的几行：{out}")
    }
}

pub fn write_patch(f: &Files, input: &Value, before_change: &dyn Fn()) -> Result<String, String> {
    let edits = input
        .get("edits")
        .and_then(Value::as_array)
        .ok_or("缺 edits（一组 {path, old_text, new_text}）。")?;
    if edits.is_empty() {
        return Err("edits 是空的。".into());
    }
    if edits.len() > MAX_EDITS {
        return Err(format!("一次最多 {MAX_EDITS} 处，分几批改。"));
    }
    // 每个文件：真身、显示路径、原来的、改到现在的
    let mut staged: Vec<(PathBuf, String, String, String)> = Vec::new();
    let mut report = Vec::new();
    for (i, edit) in edits.iter().enumerate() {
        let n = i + 1;
        let raw = edit
            .get("path")
            .and_then(Value::as_str)
            .ok_or(format!("第 {n} 处缺 path。一处都没改。"))?;
        let old = edit
            .get("old_text")
            .and_then(Value::as_str)
            .ok_or(format!("第 {n} 处缺 old_text。一处都没改。"))?;
        let new = edit
            .get("new_text")
            .and_then(Value::as_str)
            .ok_or(format!("第 {n} 处缺 new_text。一处都没改。"))?;
        let replace_all = edit
            .get("replace_all")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let file = f
            .resolve_write(raw)
            .map_err(|e| format!("第 {n} 处：{e}一处都没改。"))?;
        let rel = f.rel(&file);
        if old.is_empty() {
            return Err(format!(
                "第 {n} 处（{rel}）：old_text 不能为空；新建文件用 write_file。一处都没改。"
            ));
        }
        let idx = match staged.iter().position(|(p, ..)| *p == file) {
            Some(idx) => idx,
            None => {
                let bytes = std::fs::read(&file).map_err(|_| {
                    format!("第 {n} 处：{rel} 不存在（新建用 write_file）。一处都没改。")
                })?;
                let text = String::from_utf8(bytes)
                    .map_err(|_| format!("第 {n} 处：{rel} 不是 UTF-8 文本。一处都没改。"))?;
                staged.push((file.clone(), rel.clone(), text.clone(), text));
                staged.len() - 1
            }
        };
        let current = staged[idx].3.clone();
        let mut ranges = exact_ranges(&current, old);
        let mut loose = false;
        if ranges.is_empty() {
            ranges = loose_ranges(&current, old);
            loose = !ranges.is_empty();
        }
        if ranges.is_empty() {
            return Err(format!(
                "第 {n} 处：在 {rel} 里找不到 old_text。一处都没改。{}",
                near_misses(&current, old)
            ));
        }
        if ranges.len() > 1 && !replace_all {
            let lines: Vec<String> = ranges
                .iter()
                .map(|(s, _)| line_of(&current, *s).to_string())
                .collect();
            return Err(format!(
                "第 {n} 处：old_text 在 {rel} 里有 {} 处（第 {} 行）{}。多带几行让它唯一，或者设 replace_all。一处都没改。",
                ranges.len(),
                lines.join("、"),
                if loose { "（宽松匹配）" } else { "" }
            ));
        }
        // 文件是 CRLF 换行的：换进去的也用 CRLF（模型写的多半是 LF），不留下混着的换行
        let fitted;
        let new = if all_crlf(&staged[idx].2) && !all_crlf(new) && new.contains('\n') {
            fitted = new.replace("\r\n", "\n").replace('\n', "\r\n");
            fitted.as_str()
        } else {
            new
        };
        let mut next = current.clone();
        for (s, e) in ranges.iter().rev() {
            next.replace_range(*s..*e, new);
        }
        let at = ranges[0].0;
        let shown = excerpt(&next, at, at + new.trim_end_matches('\n').len());
        let mut line = format!(
            "{rel} 第 {} 行{}{}：\n{shown}",
            line_of(&current, at),
            if ranges.len() > 1 {
                format!("等 {} 处", ranges.len())
            } else {
                String::new()
            },
            if loose {
                "（宽松匹配：忽略了行尾空白、中英文标点的差别；那一段整个换成了 new_text，标点照 new_text 的）"
            } else {
                ""
            }
        );
        if line.ends_with('\n') {
            line.pop();
        }
        report.push(line);
        staged[idx].3 = next;
    }
    let files: Vec<(PathBuf, Option<Vec<u8>>, Vec<u8>)> = staged
        .iter()
        .filter(|(_, _, b, a)| b != a)
        .map(|(p, _, b, a)| {
            (
                p.clone(),
                Some(b.clone().into_bytes()),
                a.clone().into_bytes(),
            )
        })
        .collect();
    if !files.is_empty() {
        before_change();
    }
    let changed: Vec<PathBuf> = files.iter().map(|(p, _, _)| p.clone()).collect();
    commit(f, files)?;
    for (path, _, _, after) in &staged {
        f.remember(path, after.as_bytes());
    }
    Ok(format!(
        "改好了 {} 处：\n\n{}{}",
        edits.len(),
        report.join("\n\n"),
        unsnapped_note(f, &changed)
    ))
}

/// 引擎出的新文件写进项目（`engines::Said::outputs`）：`save_as` 写了就另存到那里（几份时当文件夹）；没写、原文件在项目里能改的
/// 文件夹里、只出一份、后缀一样：换掉原文件；别的存进主文件夹（同名的已经有了加「 (2)」）。项目外的文件从不改
pub fn place(
    f: &Files,
    outputs: &[crate::engines::Output],
    source: Option<&Path>,
    save_as: Option<&str>,
    before_change: &dyn Fn(),
) -> Result<String, String> {
    if outputs.is_empty() {
        return Ok(String::new());
    }
    let ext = |p: &Path| p.extension().map(|e| e.to_string_lossy().to_lowercase());
    let clean = |name: &str| -> String {
        let n: String = name
            .chars()
            .map(|c| {
                if c == '/' || c == '\\' || c.is_control() {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        let n = n.trim().trim_start_matches('.').to_string();
        if n.is_empty() {
            "引擎交回的文件".into()
        } else {
            n
        }
    };
    // 换原文件也要过写的检查（能改的文件夹、不在 .git 里、「工」划的范围）：过不了的另存
    let own = source.filter(|s| s.is_file() && f.resolve_write(&s.to_string_lossy()).is_ok_and(|p| p == **s));
    let mut targets: Vec<(PathBuf, bool)> = Vec::new();
    // 不重名：这一批里已经有了（`disk`：或者盘上已经有了）就加「 (2)」
    let unique = |mut p: PathBuf, targets: &[(PathBuf, bool)], disk: bool| -> PathBuf {
        let (stem, dot) = {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            match name.rsplit_once('.') {
                Some((a, b)) if !a.is_empty() => (a.to_string(), format!(".{b}")),
                _ => (name, String::new()),
            }
        };
        let mut n = 2;
        while (disk && p.exists()) || targets.iter().any(|(t, _)| *t == p) {
            p = p.with_file_name(format!("{stem} ({n}){dot}"));
            n += 1;
        }
        p
    };
    for o in outputs {
        let (path, replace) = match save_as {
            Some(raw) if outputs.len() == 1 => (f.resolve_write(raw)?, false),
            Some(raw) => (
                unique(f.resolve_write(&format!("{}/{}", raw.trim_end_matches('/'), clean(&o.filename)))?, &targets, false),
                false,
            ),
            None => match own {
                Some(src) if outputs.len() == 1 && ext(src) == ext(Path::new(&o.filename)) => {
                    (src.to_path_buf(), true)
                }
                _ => (unique(f.resolve_write(&clean(&o.filename))?, &targets, true), false),
            },
        };
        targets.push((path, replace));
    }
    let replaced: Vec<PathBuf> = targets.iter().filter(|(p, _)| p.exists()).map(|(p, _)| p.clone()).collect();
    let note = unsnapped_note(f, &replaced);
    before_change();
    let files = targets
        .iter()
        .zip(outputs)
        .map(|((p, _), o)| (p.clone(), std::fs::read(p).ok(), o.bytes.clone()))
        .collect();
    commit(f, files)?;
    let lines: Vec<String> = targets
        .iter()
        .map(|(p, replace)| {
            let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
            format!(
                "- {}（{}{}）",
                f.rel(p),
                human(size),
                if *replace {
                    "，换掉了原文件"
                } else {
                    ""
                }
            )
        })
        .collect();
    Ok(format!("交回的文件写进了项目：\n{}{note}", lines.join("\n")))
}

fn human(n: u64) -> String {
    if n >= 1024 * 1024 {
        format!("{:.1} MB", n as f64 / 1048576.0)
    } else {
        format!("{} KB", n.div_ceil(1024))
    }
}

#[cfg(test)]
thread_local! {
    /// 测试用：第几个文件改名时假装失败
    pub(crate) static FAIL_RENAME_AT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// 一起写：先全部写成临时文件，再一个个改名；改名中途失败就把已经换掉的写回原样（原来没有的删掉）
pub fn commit(f: &Files, files: Vec<(PathBuf, Option<Vec<u8>>, Vec<u8>)>) -> Result<(), String> {
    let mut temps: Vec<PathBuf> = Vec::new();
    let cleanup = |temps: &[PathBuf]| {
        for t in temps {
            let _ = std::fs::remove_file(t);
        }
    };
    for (path, _, content) in &files {
        let dir = path.parent().ok_or("路径不对。")?;
        if let Err(e) = std::fs::create_dir_all(dir) {
            cleanup(&temps);
            return Err(format!("建不了文件夹 {}：{e}。一处都没改。", f.rel(dir)));
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let temp = dir.join(format!(
            ".{name}.pith-{}.tmp",
            crate::common::new_uid().unwrap_or_else(|_| "x".into())
        ));
        let written = std::fs::write(&temp, content).and_then(|_| match std::fs::metadata(path) {
            Ok(meta) => std::fs::set_permissions(&temp, meta.permissions()),
            Err(_) => Ok(()),
        });
        if let Err(e) = written {
            let _ = std::fs::remove_file(&temp);
            cleanup(&temps);
            return Err(format!("写不进 {}：{e}。一处都没改。", f.rel(path)));
        }
        temps.push(temp);
    }
    for (i, ((path, _, _), temp)) in files.iter().zip(&temps).enumerate() {
        #[cfg(test)]
        let forced = FAIL_RENAME_AT.with(|x| x.get()) == Some(i);
        #[cfg(not(test))]
        let forced = false;
        let renamed = if forced {
            Err(std::io::Error::other("测试里假装失败"))
        } else {
            std::fs::rename(temp, path)
        };
        if let Err(e) = renamed {
            let mut stuck: Vec<String> = Vec::new();
            for (done, prior, _) in &files[..i] {
                // 写回也走临时文件加改名：断在半路不留半份
                let restored = match prior {
                    Some(bytes) => {
                        let back = done.with_extension(format!("pith-{}.tmp", crate::common::new_uid().unwrap_or_else(|_| "back".into())));
                        std::fs::write(&back, bytes).and_then(|_| std::fs::rename(&back, done)).inspect_err(|_| {
                            let _ = std::fs::remove_file(&back);
                        })
                    }
                    None => std::fs::remove_file(done),
                };
                if restored.is_err() {
                    stuck.push(f.rel(done));
                }
            }
            cleanup(&temps[i..]);
            if !stuck.is_empty() {
                return Err(format!(
                    "换不了 {}：{e}。这几个文件已经改了、没能写回原样，请站主看一下：{}。",
                    f.rel(path),
                    stuck.join("、")
                ));
            }
            return Err(format!(
                "换不了 {}：{e}。已经写回原样，一处都没改。",
                f.rel(path)
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    pub(crate) fn project(
        name: &str,
    ) -> (crate::db::tests::TempDir, crate::db::tests::TempDir, Files) {
        let a = crate::db::tests::temp_dir(&format!("{name}-main"));
        let b = crate::db::tests::temp_dir(&format!("{name}-ro"));
        let files = Files::new(vec![
            (a.canonicalize().unwrap(), true),
            (b.canonicalize().unwrap(), false),
        ]);
        (a, b, files)
    }

    fn edit(path: &str, old: &str, new: &str) -> Value {
        json!({ "path": path, "old_text": old, "new_text": new })
    }

    #[test]
    fn writes_stay_in_writable_folders_and_out_of_git() {
        let (_a, _b, f) = project("w1");
        let ro = f.folders[1].0.clone();
        std::fs::create_dir_all(f.root.join(".git")).unwrap();
        assert!(f.resolve_write("new/dir/a.txt").is_ok());
        assert!(f.resolve_write("../x.txt").unwrap_err().contains(".."));
        assert!(f.resolve_write(".git/config").unwrap_err().contains(".git"));
        assert!(
            f.resolve_write(&ro.join("a.txt").to_string_lossy())
                .unwrap_err()
                .contains("只读")
        );
        assert!(f.resolve_write("/etc/hosts").unwrap_err().contains("不在"));
        let data = crate::db::tests::temp_dir("w1-data");
        assert!(
            f.resolve_write(&data.join("pith.db").to_string_lossy())
                .unwrap_err()
                .contains("不在"),
            "数据目录写不了"
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&*data, f.root.join("out")).unwrap();
            assert!(
                f.resolve_write("out/x.txt").unwrap_err().contains("不在"),
                "软链接指出去的不认"
            );
        }
    }

    #[test]
    fn write_file_needs_a_fresh_read_of_existing_files() {
        let (_a, _b, f) = project("w2");
        let none = || {};
        assert!(
            write_file(&f, &json!({ "path": "a.txt", "content": "one\n" }), &none)
                .unwrap()
                .contains("新建")
        );
        std::fs::write(f.root.join("b.txt"), "b\n").unwrap();
        assert!(
            write_file(&f, &json!({ "path": "b.txt", "content": "x" }), &none)
                .unwrap_err()
                .contains("先用 read_file")
        );
        crate::project::read::read_file(&f, &json!({ "path": "b.txt" })).unwrap();
        std::fs::write(f.root.join("b.txt"), "changed\n").unwrap();
        assert!(
            write_file(&f, &json!({ "path": "b.txt", "content": "x" }), &none)
                .unwrap_err()
                .contains("又变了")
        );
        crate::project::read::read_file(&f, &json!({ "path": "b.txt" })).unwrap();
        let snapped = std::cell::Cell::new(0);
        write_file(&f, &json!({ "path": "b.txt", "content": "x" }), &|| {
            snapped.set(snapped.get() + 1)
        })
        .unwrap();
        assert_eq!(std::fs::read_to_string(f.root.join("b.txt")).unwrap(), "x");
        assert_eq!(snapped.get(), 1, "改之前拍了快照");
        write_file(&f, &json!({ "path": "b.txt", "content": "y" }), &none).unwrap();
    }

    #[test]
    fn a_patch_batch_is_all_or_nothing() {
        let (_a, _b, f) = project("w3");
        std::fs::write(f.root.join("a.txt"), "alpha\nbeta\n").unwrap();
        std::fs::write(f.root.join("b.txt"), "gamma\n").unwrap();
        let err = write_patch(
            &f,
            &json!({ "edits": [edit("a.txt", "alpha", "ALPHA"), edit("b.txt", "missing", "x")] }),
            &|| {},
        )
        .unwrap_err();
        assert!(err.contains("第 2 处") && err.contains("一处都没改"));
        assert_eq!(
            std::fs::read_to_string(f.root.join("a.txt")).unwrap(),
            "alpha\nbeta\n"
        );
        let out = write_patch(
            &f,
            &json!({ "edits": [edit("a.txt", "alpha", "ALPHA"), edit("b.txt", "gamma", "GAMMA")] }),
            &|| {},
        )
        .unwrap();
        assert!(out.contains("改好了 2 处"));
        assert_eq!(
            std::fs::read_to_string(f.root.join("b.txt")).unwrap(),
            "GAMMA\n"
        );
        FAIL_RENAME_AT.with(|x| x.set(Some(1)));
        let err = write_patch(
            &f,
            &json!({ "edits": [edit("a.txt", "ALPHA", "one"), edit("b.txt", "GAMMA", "two")] }),
            &|| {},
        )
        .unwrap_err();
        FAIL_RENAME_AT.with(|x| x.set(None));
        assert!(err.contains("写回原样"));
        assert_eq!(
            std::fs::read_to_string(f.root.join("a.txt")).unwrap(),
            "ALPHA\nbeta\n"
        );
    }

    #[test]
    fn engine_outputs_replace_the_original_or_land_in_the_main_folder() {
        let (_a, _b, f) = project("w5");
        let out = |name: &str, bytes: &[u8]| crate::engines::Output {
            filename: name.into(),
            mime_type: "application/octet-stream".into(),
            bytes: bytes.to_vec(),
        };
        std::fs::write(f.root.join("a.docx"), "old").unwrap();
        let src = f.root.join("a.docx");
        let text = place(&f, &[out("a.docx", b"new")], Some(&src), None, &|| {}).unwrap();
        assert!(text.contains("换掉了原文件") && std::fs::read(&src).unwrap() == b"new");
        place(
            &f,
            &[out("a.docx", b"v2")],
            Some(&src),
            Some("out/b.docx"),
            &|| {},
        )
        .unwrap();
        assert_eq!(std::fs::read(f.root.join("out/b.docx")).unwrap(), b"v2");
        // 项目外的原文件（文献库、知识库）不改：存进主文件夹，同名的加 (2)
        let lib = crate::db::tests::temp_dir("w5-lib");
        let outside = lib.join("a.docx");
        std::fs::write(&outside, "lib").unwrap();
        let text = place(&f, &[out("a.docx", b"x")], Some(&outside), None, &|| {}).unwrap();
        assert!(text.contains("a (2).docx"), "{text}");
        assert_eq!(std::fs::read(&outside).unwrap(), b"lib");
        assert!(
            place(
                &f,
                &[out("x.pdf", b"x")],
                None,
                Some(&f.folders[1].0.join("x.pdf").to_string_lossy()),
                &|| {}
            )
            .unwrap_err()
            .contains("只读")
        );
    }

    /// 审核 C1、C2、C4、C5
    #[test]
    fn unsnapped_files_crlf_names_and_big_files() {
        let (_a, _b, f) = project("w6");
        let none = || {};
        // C1：换掉被忽略的文件，结果里说撤销不回来；新建的、拍得到的不说
        std::fs::write(f.root.join(".gitignore"), ".env\nout/\n").unwrap();
        std::fs::write(f.root.join(".env"), "A=1\n").unwrap();
        crate::project::read::read_file(&f, &json!({ "path": ".env" })).unwrap();
        let out = write_file(&f, &json!({ "path": ".env", "content": "A=2\n" }), &none).unwrap();
        assert!(out.contains("不在快照里"), "{out}");
        std::fs::create_dir_all(f.root.join("out")).unwrap();
        std::fs::write(f.root.join("out/r.md"), "old\n").unwrap();
        let out = write_patch(&f, &json!({ "edits": [edit("out/r.md", "old", "new")] }), &none).unwrap();
        assert!(out.contains("不在快照里"), "{out}");
        let out = write_file(&f, &json!({ "path": "plain.md", "content": "x" }), &none).unwrap();
        assert!(!out.contains("不在快照里"));
        // C2：CRLF 的文件换进去的也是 CRLF
        std::fs::write(f.root.join("w.txt"), "one\r\ntwo\r\nthree\r\n").unwrap();
        write_patch(&f, &json!({ "edits": [edit("w.txt", "two", "TWO\nmore")] }), &none).unwrap();
        assert_eq!(std::fs::read(f.root.join("w.txt")).unwrap(), b"one\r\nTWO\r\nmore\r\nthree\r\n");
        // C5：`.GIT` 也不让写
        assert!(f.resolve_write(".GIT/hooks/pre-commit").unwrap_err().contains(".git"));
        // C5：超过 8 MB 的读过也记一笔，之后能换掉
        let big = f.root.join("big.log");
        std::fs::write(&big, "x\n".repeat(5 * 1024 * 1024)).unwrap();
        crate::project::read::read_file(&f, &json!({ "path": "big.log", "line_count": 2 })).unwrap();
        write_file(&f, &json!({ "path": "big.log", "content": "small\n" }), &none).unwrap();
        assert_eq!(std::fs::read_to_string(&big).unwrap(), "small\n");
        // C4：一次交回几份同名的不互相盖掉；「工」不能经引擎换掉划给它以外的原文件
        let out = |name: &str, bytes: &[u8]| crate::engines::Output { filename: name.into(), mime_type: "application/pdf".into(), bytes: bytes.to_vec() };
        place(&f, &[out("p.pdf", b"1"), out("p.pdf", b"2")], None, Some("parts"), &none).unwrap();
        assert_eq!(std::fs::read(f.root.join("parts/p.pdf")).unwrap(), b"1");
        assert_eq!(std::fs::read(f.root.join("parts/p (2).pdf")).unwrap(), b"2");
        std::fs::create_dir_all(f.root.join("mine")).unwrap();
        std::fs::write(f.root.join("src.docx"), "orig").unwrap();
        let crew = f.with_only(vec![f.root.join("mine")]);
        let _ = place(&crew, &[out("src.docx", b"new")], Some(&f.root.join("src.docx")), None, &none);
        assert_eq!(std::fs::read(f.root.join("src.docx")).unwrap(), b"orig");
    }

    #[test]
    fn misses_show_the_closest_lines_and_many_matches_list_lines() {
        let (_a, _b, f) = project("w4");
        std::fs::write(
            f.root.join("a.py"),
            "def main():\n    print('hi')\nx = 1\nx = 1\n",
        )
        .unwrap();
        let err = write_patch(
            &f,
            &json!({ "edits": [edit("a.py", "\tprint('hi')", "\tprint('yo')")] }),
            &|| {},
        )
        .unwrap_err();
        assert!(err.contains("第 2 行") && err.contains("只差空白"), "{err}");
        let err = write_patch(
            &f,
            &json!({ "edits": [edit("a.py", "x = 1", "x = 2")] }),
            &|| {},
        )
        .unwrap_err();
        assert!(err.contains("第 3、4 行"), "{err}");
        let out = write_patch(&f, &json!({ "edits": [{ "path": "a.py", "old_text": "x = 1", "new_text": "x = 2", "replace_all": true }] }), &|| {}).unwrap();
        assert!(out.contains("等 2 处"));
        std::fs::write(f.root.join("c.md"), "你好，世界。  \n").unwrap();
        let out = write_patch(
            &f,
            &json!({ "edits": [edit("c.md", "你好,世界.", "Hello")] }),
            &|| {},
        )
        .unwrap();
        assert!(out.contains("宽松匹配"));
    }
}
