//! `apply_patch`（2.0.0 第 6 期，`decisions/0055`）：OpenAI 的 V4A 补丁格式，GPT 这一家（`Provider::Openai`）用它代替 `write_patch`。
//! 源自 Peck 的 `harness/tools/v4a.rs`，照 Pith 改写。格式：
//!
//! ```text
//! *** Begin Patch
//! *** Add File: path/new.txt
//! +第一行
//! *** Update File: src/app.ts
//! *** Move to: src/main.ts        （可选：改名）
//! @@ function render() {           （可选：先找到这一行，再在它后面找下面这段）
//!  原样的一行
//! -删掉的一行
//! +加上的一行
//! *** End of File                  （可选：这一段在文件末尾）
//! *** Delete File: old.txt
//! *** End Patch
//! ```
//!
//! 整份先在内存里算好、校验完再一起写（`write::commit`）；找不到上下文一处都不改，报是哪个文件的哪一段。
//! 匹配先精确、再忽略行尾空白、再忽略两头空白。每一行的换行照原来的（CRLF 的还是 CRLF，混着的不整份改）。
//! 删的文件快照里要有（撤销得回来）；快照不拍的不删。要删的先改个名字放着，别的都写成了才真删，写不成就改回来。

use std::path::PathBuf;

use serde_json::Value;

use super::read::Files;
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Add {
        path: String,
        content: String,
    },
    Delete {
        path: String,
    },
    Update {
        path: String,
        move_to: Option<String>,
        chunks: Vec<Chunk>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Chunk {
    /// `@@ ` 后面的那一行：先找到它，这一段在它后面找。
    pub anchor: Option<String>,
    /// 原来的几行（上下文 + 删掉的），按顺序。
    pub old: Vec<String>,
    /// 改成的几行（上下文 + 加上的）。
    pub new: Vec<String>,
    /// 这一段在文件末尾。
    pub eof: bool,
}

/// 补丁的文字：参数叫 `patch` 或 `input`（OpenAI 自己的工具叫 input）。
pub fn patch_text(input: &Value) -> Option<&str> {
    input
        .get("patch")
        .or_else(|| input.get("input"))
        .and_then(Value::as_str)
}

pub fn parse(text: &str) -> Result<Vec<Op>, String> {
    let mut lines: Vec<&str> = text.lines().collect();
    // 包在 ``` 里的、前后有空行的都认。
    while lines
        .first()
        .is_some_and(|l| l.trim().is_empty() || l.trim_start().starts_with("```"))
    {
        lines.remove(0);
    }
    while lines
        .last()
        .is_some_and(|l| l.trim().is_empty() || l.trim_start().starts_with("```"))
    {
        lines.pop();
    }
    if lines.first().map(|l| l.trim()) != Some("*** Begin Patch") {
        return Err("补丁要以「*** Begin Patch」开头。".into());
    }
    if lines.last().map(|l| l.trim()) != Some("*** End Patch") {
        return Err("补丁要以「*** End Patch」结尾。".into());
    }
    let body = &lines[1..lines.len() - 1];
    let mut ops = Vec::new();
    let mut i = 0;
    while i < body.len() {
        let line = body[i];
        if line.trim().is_empty() {
            i += 1;
            continue;
        }
        if let Some(path) = line.strip_prefix("*** Add File: ") {
            i += 1;
            let mut content = String::new();
            while i < body.len() && !body[i].starts_with("*** ") {
                let l = body[i];
                let Some(rest) = l.strip_prefix('+') else {
                    return Err(format!(
                        "Add File {path}：每一行都要以 + 开头（第 {} 行不是）。",
                        i + 2
                    ));
                };
                content.push_str(rest);
                content.push('\n');
                i += 1;
            }
            ops.push(Op::Add {
                path: path.trim().to_string(),
                content,
            });
        } else if let Some(path) = line.strip_prefix("*** Delete File: ") {
            ops.push(Op::Delete {
                path: path.trim().to_string(),
            });
            i += 1;
        } else if let Some(path) = line.strip_prefix("*** Update File: ") {
            i += 1;
            let mut move_to = None;
            if let Some(to) = body.get(i).and_then(|l| l.strip_prefix("*** Move to: ")) {
                move_to = Some(to.trim().to_string());
                i += 1;
            }
            let mut chunks: Vec<Chunk> = Vec::new();
            let mut cur: Option<Chunk> = None;
            while i < body.len() {
                let l = body[i];
                if l.starts_with("*** ") && l.trim() != "*** End of File" {
                    break;
                }
                if l.trim() == "*** End of File" {
                    cur.get_or_insert_with(Chunk::default).eof = true;
                    i += 1;
                    continue;
                }
                if let Some(rest) = l.strip_prefix("@@") {
                    if let Some(c) = cur.take() {
                        chunks.push(c);
                    }
                    let anchor = rest.trim();
                    cur = Some(Chunk {
                        anchor: (!anchor.is_empty()).then(|| anchor.to_string()),
                        ..Default::default()
                    });
                    i += 1;
                    continue;
                }
                let c = cur.get_or_insert_with(Chunk::default);
                if c.eof {
                    return Err(format!(
                        "Update File {path}：*** End of File 后面不能再有改动。"
                    ));
                }
                match l.chars().next() {
                    Some('+') => c.new.push(l[1..].to_string()),
                    Some('-') => c.old.push(l[1..].to_string()),
                    Some(' ') => {
                        c.old.push(l[1..].to_string());
                        c.new.push(l[1..].to_string());
                    }
                    None => {
                        c.old.push(String::new());
                        c.new.push(String::new());
                    }
                    _ => {
                        return Err(format!(
                            "Update File {path}：「{l}」要以空格、+、- 或 @@ 开头。"
                        ));
                    }
                }
                i += 1;
            }
            if let Some(c) = cur.take() {
                chunks.push(c);
            }
            if chunks.is_empty() && move_to.is_none() {
                return Err(format!("Update File {path}：没有要改的。"));
            }
            ops.push(Op::Update {
                path: path.trim().to_string(),
                move_to,
                chunks,
            });
        } else {
            return Err(format!(
                "看不懂这一行：「{line}」（要 *** Add File / Update File / Delete File）。"
            ));
        }
    }
    if ops.is_empty() {
        return Err("补丁里没有要改的文件。".into());
    }
    Ok(ops)
}

/// 补丁动到哪些文件（加、删、改、挪去的地方）
pub fn targets(input: &Value) -> Vec<String> {
    patch_text(input)
        .and_then(|t| parse(t).ok())
        .map(|ops| {
            ops.into_iter()
                .flat_map(|o| match o {
                    Op::Add { path, .. } | Op::Delete { path } => vec![path],
                    Op::Update { path, move_to, .. } => {
                        std::iter::once(path).chain(move_to).collect()
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 在 `lines[from..]` 里找 `want` 这一串：先精确，再忽略行尾空白，再忽略两头空白。`eof` 先试文件末尾。
fn seek(lines: &[String], want: &[String], from: usize, eof: bool) -> Option<usize> {
    if want.is_empty() {
        return Some(if eof {
            lines.len()
        } else {
            from.min(lines.len())
        });
    }
    if want.len() > lines.len() {
        return None;
    }
    let tests: [fn(&str, &str) -> bool; 3] = [
        |a, b| a == b,
        |a, b| a.trim_end() == b.trim_end(),
        |a, b| a.trim() == b.trim(),
    ];
    for same in tests {
        let at = |s: usize| want.iter().enumerate().all(|(k, w)| same(&lines[s + k], w));
        if eof {
            let s = lines.len() - want.len();
            if s >= from && at(s) {
                return Some(s);
            }
        }
        if let Some(s) = (from..=lines.len() - want.len()).find(|&s| at(s)) {
            return Some(s);
        }
    }
    None
}

/// 宽松匹配（忽略空白）命中时，以文件里原来的为准：上下文行照文件原样，新加的行把补丁的缩进换成文件的
/// （模型常把 4 个空格写成 Tab：不换的话整个文件的缩进被悄悄改掉）。
fn reindent(old: &[String], original: &[String], new: &[String]) -> Vec<String> {
    if old == original {
        return new.to_vec();
    }
    let lead = |s: &str| s[..s.len() - s.trim_start().len()].to_string();
    let shift = old
        .iter()
        .zip(original)
        .find(|(o, f)| !o.trim().is_empty() && lead(o) != lead(f))
        .map(|(o, f)| (lead(o), lead(f)));
    new.iter()
        .map(|n| {
            if let Some(k) = old.iter().position(|o| o == n) {
                return original[k].clone();
            }
            match &shift {
                Some((from, to)) if !from.is_empty() && n.starts_with(from.as_str()) => {
                    format!("{to}{}", &n[from.len()..])
                }
                _ => n.clone(),
            }
        })
        .collect()
}

/// 把一个文件按段改好（内存里）。
fn apply_chunks(path: &str, text: &str, chunks: &[Chunk]) -> Result<String, String> {
    let trailing = text.ends_with('\n');
    // 每一行记着自己的换行：CRLF 的照样 CRLF，混着的各是各的；新加的行跟它换掉的那一行（没有就跟多数）
    let mut lines: Vec<String> = Vec::new();
    let mut ends: Vec<&str> = Vec::new();
    for piece in text.split_inclusive('\n') {
        let (line, end) = match piece.strip_suffix("\r\n") {
            Some(l) => (l, "\r\n"),
            None => match piece.strip_suffix('\n') {
                Some(l) => (l, "\n"),
                None => (piece, ""),
            },
        };
        lines.push(line.to_string());
        ends.push(end);
    }
    let crlf = ends.iter().filter(|e| **e == "\r\n").count();
    let eol = if crlf > 0 && crlf * 2 >= ends.iter().filter(|e| !e.is_empty()).count() { "\r\n" } else { "\n" };
    let mut cursor = 0usize;
    let mut edits: Vec<(usize, usize, Vec<String>)> = Vec::new();
    for (n, c) in chunks.iter().enumerate() {
        if let Some(anchor) = &c.anchor {
            let found =
                seek(&lines, std::slice::from_ref(anchor), cursor, false).ok_or_else(|| {
                    format!(
                        "{path} 第 {} 段：找不到「@@ {anchor}」这一行。一处都没改。",
                        n + 1
                    )
                })?;
            cursor = found + 1;
        }
        // 只有加的行、又没有 @@ 定位：加在文件末尾（和 Codex 的 apply_patch 一样），不是开头。
        let eof = c.eof || (c.old.is_empty() && c.anchor.is_none());
        let at = seek(&lines, &c.old, cursor, eof).ok_or_else(|| {
            let first = c.old.iter().find(|l| !l.trim().is_empty()).cloned().unwrap_or_default();
            format!("{path} 第 {} 段：找不到要改的那几行（从「{}」开始）。先 read_file 看看现在的样子。一处都没改。", n + 1, first.trim())
        })?;
        let original = lines[at..at + c.old.len()].to_vec();
        edits.push((at, c.old.len(), reindent(&c.old, &original, &c.new)));
        cursor = at + c.old.len();
    }
    edits.sort_by_key(|e| e.0);
    for (at, len, new) in edits.into_iter().rev() {
        // 第 k 行跟换掉的那一段的第 k 行（多出来的跟最后一行）；换掉的是空段就跟后面那一行
        let own = |k: usize| -> &str {
            let i = if len > 0 { at + k.min(len - 1) } else { at };
            ends.get(i).copied().filter(|e| !e.is_empty()).unwrap_or(eol)
        };
        let fitted: Vec<&str> = (0..new.len()).map(own).collect();
        ends.splice(at..at + len, fitted);
        lines.splice(at..at + len, new);
    }
    let mut out = String::with_capacity(text.len());
    let last = lines.len().saturating_sub(1);
    for (i, (line, end)) in lines.iter().zip(&ends).enumerate() {
        out.push_str(line);
        // 原来以换行结尾（或者是空文件）就照样以换行结尾；原来没有就不加。
        if i < last || trailing || text.is_empty() {
            out.push_str(if end.is_empty() { eol } else { end });
        }
    }
    Ok(out)
}

pub fn apply_patch(f: &Files, input: &Value, before_change: &dyn Fn()) -> Result<String, String> {
    let text =
        patch_text(input).ok_or("缺 patch（V4A 格式，*** Begin Patch … *** End Patch）。")?;
    let ops = parse(text)?;
    // 每个文件：真身、显示路径、原来的（没有为空）、改成的（删掉为空）
    let mut staged: Vec<(PathBuf, String, Option<String>, Option<String>)> = Vec::new();
    // 要删的不是文字的文件：原来的字节（写不成时照这个写回去）
    let mut raw: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let read = |p: &PathBuf, rel: &str| -> Result<Option<String>, String> {
        match std::fs::read(p) {
            Ok(b) => String::from_utf8(b)
                .map(Some)
                .map_err(|_| format!("{rel} 不是 UTF-8 文本。一处都没改。")),
            Err(_) => Ok(None),
        }
    };
    let resolve = |raw: &str| f.resolve_write(raw).map_err(|e| format!("{e}一处都没改。"));
    let mut report = Vec::new();
    for op in &ops {
        match op {
            Op::Add { path, content } => {
                let file = resolve(path)?;
                let rel = f.rel(&file);
                // 这份补丁前面刚删掉的：先删再建，就是整个换掉
                if let Some(i) = staged.iter().position(|(p, _, _, after)| *p == file && after.is_none()) {
                    report.push(format!("重建 {rel}（{} 行）", content.lines().count()));
                    staged[i].3 = Some(content.clone());
                    continue;
                }
                if staged.iter().any(|(p, ..)| *p == file) || file.exists() {
                    return Err(format!(
                        "{rel} 已经有了：改它用 *** Update File。一处都没改。"
                    ));
                }
                report.push(format!("新建 {rel}（{} 行）", content.lines().count()));
                staged.push((file, rel, None, Some(content.clone())));
            }
            Op::Delete { path } => {
                let file = resolve(path)?;
                let rel = f.rel(&file);
                if f.unsnapped(&file) {
                    return Err(format!(
                        "{rel} 快照不拍（.gitignore 里的），删了撤销不回来：要删用 bash_run（会先问站主）。一处都没改。"
                    ));
                }
                // 这份补丁前面建的、改的：按那时的算；不然读盘上的（不是文字的也能删）
                let before = match staged.iter().position(|(p, ..)| *p == file) {
                    Some(i) => {
                        let (_, _, before, after) = staged.remove(i);
                        if after.is_none() {
                            return Err(format!("{rel} 在这份补丁里已经删过了。一处都没改。"));
                        }
                        before
                    }
                    None => {
                        let bytes = std::fs::read(&file).map_err(|_| format!("{rel} 不存在，删不了。一处都没改。"))?;
                        let text = String::from_utf8_lossy(&bytes).into_owned();
                        if text.as_bytes() != bytes {
                            raw.push((file.clone(), bytes));
                        }
                        Some(text)
                    }
                };
                report.push(format!("删掉 {rel}"));
                if before.is_some() {
                    staged.push((file, rel, before, None));
                }
            }
            Op::Update {
                path,
                move_to,
                chunks,
            } => {
                let file = resolve(path)?;
                let rel = f.rel(&file);
                let (before, current) = match staged.iter().position(|(p, ..)| *p == file) {
                    Some(i) => (staged[i].2.clone(), staged[i].3.clone()),
                    None => {
                        let b = read(&file, &rel)?;
                        (b.clone(), b)
                    }
                };
                let current = current
                    .ok_or_else(|| format!("{rel} 不存在（新建用 *** Add File）。一处都没改。"))?;
                let next = apply_chunks(&rel, &current, chunks)?;
                staged.retain(|(p, ..)| *p != file);
                // 改名成自己就是不改名：不然先写后删，文件就没了
                let target = match move_to {
                    Some(to) => Some(resolve(to)?).filter(|t| *t != file),
                    None => None,
                };
                match target {
                    Some(target) => {
                        let trel = f.rel(&target);
                        if target.exists() || staged.iter().any(|(p, ..)| *p == target) {
                            return Err(format!("{trel} 已经有了，不能改名过去。一处都没改。"));
                        }
                        report.push(format!("改 {rel} 并改名成 {trel}"));
                        staged.push((file, rel, before, None));
                        staged.push((target, trel, None, Some(next)));
                    }
                    None => {
                        report.push(format!("改 {rel}（{} 段）", chunks.len()));
                        staged.push((file, rel, before, Some(next)));
                    }
                }
            }
        }
    }
    let writes: Vec<(PathBuf, Option<Vec<u8>>, Vec<u8>)> = staged
        .iter()
        .filter_map(|(p, _, before, after)| {
            after
                .as_ref()
                .filter(|a| Some(*a) != before.as_ref())
                .map(|a| {
                    let prior = raw.iter().find(|(r, _)| r == p).map(|(_, b)| b.clone()).or_else(|| before.clone().map(String::into_bytes));
                    (p.clone(), prior, a.clone().into_bytes())
                })
        })
        .collect();
    if staged.iter().any(|(_, _, b, a)| b != a) {
        before_change();
    }
    let note = super::write::unsnapped_note(f, &writes.iter().filter(|(_, prior, _)| prior.is_some()).map(|(p, _, _)| p.clone()).collect::<Vec<_>>());
    // 要删的先改名放着：别的都写成了才真删；哪一步不成就改回来，一处都不改
    let mut parked: Vec<(PathBuf, PathBuf)> = Vec::new();
    let unpark = |parked: &[(PathBuf, PathBuf)]| {
        for (from, to) in parked.iter().rev() {
            let _ = std::fs::rename(to, from);
        }
    };
    for (p, rel, _, after) in &staged {
        if after.is_some() {
            continue;
        }
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let to = p.with_file_name(format!(".{name}.pith-{}.tmp", crate::common::new_uid().unwrap_or_else(|_| "del".into())));
        if let Err(e) = std::fs::rename(p, &to) {
            unpark(&parked);
            return Err(format!("删不掉 {rel}：{e}。一处都没改。"));
        }
        parked.push((p.clone(), to));
    }
    if let Err(e) = super::write::commit(f, writes) {
        unpark(&parked);
        return Err(e);
    }
    for (_, to) in &parked {
        let _ = std::fs::remove_file(to);
    }
    for (p, _, _, after) in &staged {
        if let Some(a) = after {
            f.remember(p, a.as_bytes());
        }
    }
    Ok(format!("补丁打好了：\n{}{note}", report.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn put(f: &Files, rel: &str, text: &str) {
        let p = f.root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn get(f: &Files, rel: &str) -> String {
        std::fs::read_to_string(f.root.join(rel)).unwrap()
    }

    fn files(name: &str) -> (crate::db::tests::TempDir, Files) {
        let d = crate::db::tests::temp_dir(name);
        let f = Files::new(vec![(d.canonicalize().unwrap(), true)]);
        (d, f)
    }

    #[test]
    fn adds_updates_moves_and_deletes_in_one_patch() {
        let (_d, f) = files("v4a1");
        put(
            &f,
            "src/app.ts",
            "function render() {\n  return 1;\n}\n\nfunction other() {\n  return 1;\n}\n",
        );
        put(&f, "old.txt", "x\n");
        put(&f, "a.md", "a\n");
        let patch = "*** Begin Patch\n*** Add File: notes/new.txt\n+你好\n+world\n*** Update File: src/app.ts\n@@ function other() {\n-  return 1;\n+  return 2;\n*** Update File: a.md\n*** Move to: b.md\n@@\n-a\n+b\n*** Delete File: old.txt\n*** End Patch\n";
        apply_patch(&f, &json!({ "patch": patch }), &|| {}).unwrap();
        assert_eq!(get(&f, "notes/new.txt"), "你好\nworld\n");
        assert_eq!(
            get(&f, "src/app.ts"),
            "function render() {\n  return 1;\n}\n\nfunction other() {\n  return 2;\n}\n"
        );
        assert_eq!(get(&f, "b.md"), "b\n");
        assert!(!f.root.join("a.md").exists() && !f.root.join("old.txt").exists());
    }

    #[test]
    fn loose_matches_keep_the_files_own_indentation() {
        let chunk = Chunk {
            anchor: None,
            old: vec!["def f():".into(), "\treturn 1".into()],
            new: vec!["def f():".into(), "\treturn 2".into(), "\t# done".into()],
            eof: false,
        };
        assert_eq!(
            apply_chunks("a.py", "def f():\n    return 1\n", &[chunk]).unwrap(),
            "def f():\n    return 2\n    # done\n"
        );
    }

    /// 审核 C3：混着的换行各行照旧；二进制的能删；先删再建同一个就是换掉；写不成时删的也不删
    #[test]
    fn line_endings_binary_deletes_and_failed_writes() {
        let (_d, f) = files("v4a3");
        put(&f, "mixed.txt", "a\r\nb\nc\r\n");
        apply_patch(&f, &json!({ "patch": "*** Begin Patch\n*** Update File: mixed.txt\n a\n-b\n+B\n c\n*** End Patch" }), &|| {}).unwrap();
        assert_eq!(get(&f, "mixed.txt"), "a\r\nB\nc\r\n");
        put(&f, "crlf.txt", "x\r\ny\r\n");
        apply_patch(&f, &json!({ "patch": "*** Begin Patch\n*** Update File: crlf.txt\n x\n+new\n y\n*** End Patch" }), &|| {}).unwrap();
        assert_eq!(get(&f, "crlf.txt"), "x\r\nnew\r\ny\r\n");
        std::fs::write(f.root.join("img.bin"), [0u8, 159, 146, 150, 0]).unwrap();
        apply_patch(&f, &json!({ "patch": "*** Begin Patch\n*** Delete File: img.bin\n*** End Patch" }), &|| {}).unwrap();
        assert!(!f.root.join("img.bin").exists());
        put(&f, "r.md", "old\n");
        apply_patch(&f, &json!({ "patch": "*** Begin Patch\n*** Delete File: r.md\n*** Add File: r.md\n+new\n*** End Patch" }), &|| {}).unwrap();
        assert_eq!(get(&f, "r.md"), "new\n");
        // 写到一半失败：删的那份还在，改的写回原样
        put(&f, "gone.txt", "keep\n");
        put(&f, "u.txt", "u\n");
        put(&f, "v.txt", "v\n");
        crate::project::write::FAIL_RENAME_AT.with(|x| x.set(Some(1)));
        let err = apply_patch(&f, &json!({ "patch": "*** Begin Patch\n*** Delete File: gone.txt\n*** Update File: u.txt\n-u\n+U\n*** Update File: v.txt\n-v\n+V\n*** End Patch" }), &|| {});
        crate::project::write::FAIL_RENAME_AT.with(|x| x.set(None));
        assert!(err.is_err());
        assert_eq!((get(&f, "gone.txt"), get(&f, "u.txt"), get(&f, "v.txt")), ("keep\n".into(), "u\n".into(), "v\n".into()));
        let leftovers: Vec<_> = std::fs::read_dir(&f.root).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".pith-")).collect();
        assert!(leftovers.is_empty(), "没留临时文件");
    }

    #[test]
    fn a_missing_context_changes_nothing_and_fences_hold() {
        let (_d, f) = files("v4a2");
        put(&f, "a.txt", "one\ntwo  \nthree\n");
        put(&f, "b.txt", "keep\n");
        put(&f, ".gitignore", "*.log\n");
        put(&f, "x.log", "log\n");
        let bad = "*** Begin Patch\n*** Update File: b.txt\n-keep\n+changed\n*** Update File: a.txt\n-nope\n+x\n*** End Patch";
        let err = apply_patch(&f, &json!({ "patch": bad }), &|| {}).unwrap_err();
        assert!(err.contains("a.txt") && err.contains("一处都没改"), "{err}");
        assert_eq!(get(&f, "b.txt"), "keep\n");
        apply_patch(&f, &json!({ "patch": "*** Begin Patch\n*** Update File: a.txt\n one\n-two\n+TWO\n three\n*** End Patch" }), &|| {}).unwrap();
        assert_eq!(get(&f, "a.txt"), "one\nTWO\nthree\n");
        assert!(parse("*** Update File: a\n").is_err());
        assert!(
            apply_patch(
                &f,
                &json!({ "patch": "*** Begin Patch\n*** Add File: .git/x\n+1\n*** End Patch" }),
                &|| {}
            )
            .is_err()
        );
        assert!(
            apply_patch(
                &f,
                &json!({ "patch": "*** Begin Patch\n*** Add File: ../x\n+1\n*** End Patch" }),
                &|| {}
            )
            .is_err()
        );
        assert!(
            apply_patch(
                &f,
                &json!({ "patch": "*** Begin Patch\n*** Delete File: x.log\n*** End Patch" }),
                &|| {}
            )
            .unwrap_err()
            .contains("撤销不回来")
        );
    }
}
