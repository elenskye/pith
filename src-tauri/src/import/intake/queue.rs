//! 文献入库：进队列、认文件与标识。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use rusqlite::{Connection, OptionalExtension, params};

use crate::common::{Tx, err, new_uid};
use crate::edit::CreatorInput;
use crate::import::commands::percent_decode;
use crate::metadata::net;
use crate::text;

use super::identify::{find_doi, trim_tail};
use super::{EXTENSIONS, Found, Got, MAX_BYTES, QUEUED, SKIPPED, arxiv_of, iso, url_key};

// ---------------- 进队列 ----------------

/// 要进队列的一行
#[derive(Clone, Debug, Default)]
pub struct NewJob {
    pub kind: String,
    pub source: String,
    pub label: String,
    pub staged: Option<String>,
    pub watch_id: Option<i64>,
    pub file_size: Option<i64>,
    pub file_mtime: Option<String>,
    pub found: Found,
    /// 进来就是跳过的（认不出的文件）：一句为什么
    pub skip: Option<String>,
}

/// 这一批的号：还有没做完的、或一分钟内进来过的，算同一批；不然新开一批。
/// 收起了的、已经入库只在等回头补的（`wrote`）不算没做完（不然一批的号永远停在那里）
pub fn batch_now(c: &Connection, now: &str) -> Result<i64, String> {
    let recent = iso(text_secs(now) - 60);
    let open: Option<i64> = c
        .query_row(
            "SELECT json_extract(found, '$.batch') FROM import_queue
              WHERE COALESCE(json_extract(found, '$.dismissed'), 0) = 0
                AND (status IN ('queued', 'reading', 'needs_you') OR (status = 'completing' AND COALESCE(json_extract(found, '$.wrote'), 0) = 0) OR created_at >= ?1)
              ORDER BY id DESC LIMIT 1",
            [recent],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?
        .flatten();
    match open {
        Some(b) => Ok(b),
        None => {
            let max: Option<i64> = c.query_row("SELECT MAX(json_extract(found, '$.batch')) FROM import_queue", [], |r| r.get(0)).map_err(err)?;
            Ok(max.unwrap_or(0) + 1)
        }
    }
}

/// 库里的时间（ISO）→ Unix 秒（认不出是 0）
pub fn text_secs(iso: &str) -> i64 {
    let n = |a: usize, b: usize| iso.get(a..b).and_then(|s| s.parse::<i64>().ok());
    let (Some(y), Some(mo), Some(d)) = (n(0, 4), n(5, 7), n(8, 10)) else { return 0 };
    let (h, mi, s) = (n(11, 13).unwrap_or(0), n(14, 16).unwrap_or(0), n(17, 19).unwrap_or(0));
    // Howard Hinnant 的 days_from_civil
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    days * 86400 + h * 3600 + mi * 60 + s
}

/// 写进队列，交回 uid
pub fn enqueue(c: &Connection, j: NewJob, now: &str) -> Result<String, String> {
    let uid = new_uid()?;
    let mut found = j.found;
    found.batch = batch_now(c, now)?;
    let (status, step) = if j.skip.is_some() { (SKIPPED, "done") } else { (QUEUED, "recognize") };
    c.execute(
        "INSERT INTO import_queue (uid, kind, source, label, staged, watch_id, file_size, file_mtime, status, step, error, found, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13)",
        params![uid, j.kind, j.source, j.label, j.staged, j.watch_id, j.file_size, j.file_mtime, status, step, j.skip, serde_json::to_string(&found).map_err(err)?, now],
    )
    .map_err(err)?;
    Ok(uid)
}

/// 不让收的地方（CLAUDE.md 规则 4）：`~/Zotero` 和它里面的、`~/Pith`（正式数据目录，不管现在用哪个）、`~/Documents/Sandbox/Pith Dev`、
/// 现在的数据目录；挪到别处的也认：往上哪一层里有 `zotero.sqlite`（Zotero 数据目录）、有 `library.db` 加 `backups/` 或 `attachments/`（Pith 数据目录）。
/// Studio 里面的照 Studio 的规矩：`Library/`、`Sources/`、`LLM/`、`CLI/`、`Decks/` 不收，别的能收（开发版的 Studio 在数据目录里面）。
/// 符号链接解开以后再判
pub fn forbidden(path: &Path, home: &Path, data: &Path, studio: &crate::studio::Studio) -> Option<String> {
    use crate::project::roots;
    let real = roots::real(path);
    const ZOTERO: &str = "Zotero 的文献库不收。";
    const PITH: &str = "Pith 自己的数据文件夹不收。";
    if studio.in_decks(&real) {
        return Some("Studio 的 Decks 是受保护目录。".into());
    }
    let studio_root = roots::real(&studio.root);
    if real.starts_with(&studio_root) {
        if studio.sealed().iter().any(|s| real.starts_with(roots::real(s))) {
            return Some("Studio 里放原件、模型、命令行工具的文件夹不收。".into());
        }
        // 放进 Studio 的数据目录副本照样不收（往上认到 Studio 根为止）
        return real.ancestors().take_while(|d| *d != studio_root).find_map(|d| match data_dir_kind(d)? {
            DataDir::Zotero => Some(ZOTERO.into()),
            DataDir::Pith => Some(PITH.into()),
        });
    }
    // 开发版、测试不碰正式的 Studio
    if !crate::studio::official(data) && real.starts_with(roots::real(&home.join("Documents").join("Studio"))) {
        return Some("开发版不收正式 Studio 里的。".into());
    }
    for (what, base) in roots::off_limits(home) {
        if real.starts_with(&base) {
            return Some(if what == roots::ZOTERO { ZOTERO } else { PITH }.into());
        }
    }
    if real.starts_with(roots::real(data)) {
        return Some(PITH.into());
    }
    for dir in real.ancestors() {
        match data_dir_kind(dir) {
            Some(DataDir::Zotero) => return Some(ZOTERO.into()),
            Some(DataDir::Pith) => return Some(PITH.into()),
            None => {}
        }
    }
    None
}

pub enum DataDir {
    Zotero,
    Pith,
}

/// 按里面的东西认数据目录（前端拖进来的文件夹按同样的标志认，`src/library/intake.ts` `dataDirOf`）
pub fn data_dir_kind(dir: &Path) -> Option<DataDir> {
    if dir.join("zotero.sqlite").is_file() {
        Some(DataDir::Zotero)
    } else if dir.join("library.db").is_file() && (dir.join("backups").is_dir() || dir.join("attachments").is_dir()) {
        Some(DataDir::Pith)
    } else {
        None
    }
}

/// BibTeX / RIS 的原文 → 一条一行
pub fn records_of(name: &str, text: &str) -> Result<Vec<NewJob>, String> {
    let format = crate::import::formats::detect_format(name, text).ok_or("认不出是 BibTeX 还是 RIS。")?;
    let parsed = crate::import::formats::parse(format, text)?;
    if parsed.records.is_empty() {
        return Err("里面没有找到文献记录。".into());
    }
    Ok(parsed
        .records
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let label = r.fields.get("title").map(|t| crate::text::short(t, 80)).unwrap_or_else(|| format!("{name} 第 {} 条", i + 1));
            let got = got_of_record(r);
            let mut found = Found { record: Some(got), tags: r.tags.clone(), ..Default::default() };
            found.doi = r.fields.get("DOI").and_then(|d| text::normalize_doi(d));
            found.isbn = r.fields.get("ISBN").and_then(|i| text::normalize_isbn(i)).and_then(|i| text::isbn13(&i));
            let hay = ["extra", "url", "bibtex:eprint"].iter().filter_map(|k| r.fields.get(*k)).cloned().collect::<Vec<_>>().join("\n");
            found.arxiv = r.fields.get("archiveID").and_then(|a| arxiv_of("archiveID", a)).or_else(|| arxiv_in(&hay));
            NewJob { kind: "record".into(), source: r.raw.clone(), label, found, ..Default::default() }
        })
        .collect())
}

pub fn got_of_record(r: &crate::import::formats::Record) -> Got {
    let mut fields = r.fields.clone();
    if let Some(d) = &r.date {
        fields.insert("date".into(), d.raw.clone());
    }
    let creators = r.creators.iter().map(|c| CreatorInput { role: c.role.clone(), family: c.family.clone(), given: c.given.clone(), literal: c.literal.clone() }).collect();
    Got { item_type: r.item_type.clone(), fields, creators, detail: None }
}

/// 一个文件 → 几行（PDF 一行；BibTeX / RIS 一条一行；别的一行「跳过」）
pub fn file_jobs(path: &Path) -> Vec<NewJob> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let skip = |why: String| vec![NewJob { kind: "file".into(), source: path.display().to_string(), label: name.clone(), skip: Some(why), ..Default::default() }];
    match crate::paths::extension_lowercase(Path::new(&name)).as_str() {
        "pdf" => {
            let meta = std::fs::metadata(path).ok();
            vec![NewJob {
                kind: "pdf".into(),
                source: path.display().to_string(),
                label: name.clone(),
                file_size: meta.as_ref().map(|m| m.len() as i64),
                file_mtime: meta.as_ref().and_then(|m| m.modified().ok()).map(text::iso_of),
                ..Default::default()
            }]
        }
        "bib" | "ris" => {
            let read = std::fs::metadata(path)
                .map_err(|e| format!("读不了：{e}"))
                .and_then(|m| if m.len() > 64 * 1024 * 1024 { Err("文件太大，不像文献数据。".to_string()) } else { Ok(()) })
                .and_then(|_| std::fs::read(path).map_err(|e| format!("读不了：{e}")))
                .and_then(|b| String::from_utf8(b).map_err(|_| "不是 UTF-8 编码。".to_string()))
                .and_then(|t| records_of(&name, &t));
            match read {
                Ok(mut v) => {
                    for j in &mut v {
                        j.found.record_path = Some(path.display().to_string());
                    }
                    v
                }
                Err(e) => skip(e),
            }
        }
        _ => skip("只收 PDF、BibTeX、RIS。".into()),
    }
}

/// 文件夹里（往下走）的 PDF、BibTeX、RIS：跳过隐藏的、符号链接（链出去可能到 ~/Zotero）、不让收的（每进一层都查），最多 2000 个、8 层
pub fn walk(dir: &Path, home: &Path, data: &Path, studio: &crate::studio::Studio, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 8 || out.len() >= 2000 || forbidden(dir, home, data, studio).is_some() {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    // 目录项自己的类型（不跟着链接走）
    let mut entries: Vec<(PathBuf, std::fs::FileType)> = rd.filter_map(|e| e.ok()).filter_map(|e| Some((e.path(), e.file_type().ok()?))).collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    for (p, ft) in entries {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if name.starts_with('.') || ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            walk(&p, home, data, studio, out, depth + 1);
        } else if ft.is_file() && EXTENSIONS.contains(&crate::paths::extension_lowercase(Path::new(&name)).as_str()) {
            out.push(p);
        }
        if out.len() >= 2000 {
            return;
        }
    }
}

/// 文件对话框选的文件、文件夹 → 要进队列的几行。往下走、读 BibTeX / RIS 都在这里（不拿库锁）；
/// 选的本身是链接的照解开以后的路径查 `forbidden`
pub fn jobs_of_paths(paths: &[String], home: &Path, data: &Path, studio: &crate::studio::Studio) -> Result<Vec<NewJob>, String> {
    let mut files = Vec::new();
    for p in paths {
        let path = PathBuf::from(p);
        if let Some(why) = forbidden(&path, home, data, studio) {
            return Err(why);
        }
        if path.is_dir() {
            walk(&path, home, data, studio, &mut files, 0);
        } else if path.is_file() {
            files.push(path);
        } else {
            return Err(format!("找不到「{}」。", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.clone())));
        }
    }
    Ok(files.iter().flat_map(|f| file_jobs(f)).collect())
}

/// 几行一起进队列（一个事务），交回 uid
pub fn enqueue_all(c: &Connection, jobs: Vec<NewJob>, now: &str) -> Result<Vec<String>, String> {
    let tx = Tx::begin(c)?;
    let mut out = Vec::new();
    for j in jobs {
        out.push(enqueue(&tx, j, now)?);
    }
    tx.commit()?;
    Ok(out)
}

/// 文件对话框选的文件、文件夹 → 几行（交回它们的 uid）。App 里分两段：先 `jobs_of_paths`（锁外），再 `enqueue_all`
#[cfg(test)]
pub fn add_paths(c: &Connection, paths: &[String], home: &Path, data: &Path, now: &str) -> Result<Vec<String>, String> {
    enqueue_all(c, jobs_of_paths(paths, home, data, &crate::studio::resolve(c, data))?, now)
}

/// 贴的字：BibTeX / RIS 原文一条一行；不然一个个认 DOI、arXiv、ISBN、网址
pub fn add_text(c: &Connection, input: &str, now: &str) -> Result<Vec<String>, String> {
    enqueue_all(c, jobs_of_text(input)?, now)
}

/// 贴的字里的一个：原来的写法，和它是哪个编号、网址（[`id_of`]）；认不出的是 `None`
pub type Piece = (String, Option<(&'static str, String)>);

/// 贴的字切成一个个。编号、网址里可以有逗号、分号、括号：空白隔开的一串先整个当一个，后面接着的又是一个编号、网址才切开
pub fn pieces(input: &str) -> Vec<Piece> {
    static LABEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?im)(^|[\s,，;；、(（])(doi|arxiv|isbn)(?:-1[03])?(?:[ \t]*[:：][ \t]*|[ \t]+)").unwrap());
    const MARKS: [char; 7] = [',', '，', ';', '；', '、', '。', '（'];
    let web = |s: &str| s.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("http")) && s.contains("://");
    // 这里能不能算完：裸的编号能。网址里常列着几个号，只有认得出编号、又没带查询串的 doi.org、arxiv.org 网址能
    let whole = |s: &str| !web(s) || (!s.contains(['?', '#']) && id_of(s).is_some_and(|(kind, _)| kind != "url"));
    let mut out = Vec::new();
    let mut add = |s: &str| {
        let s = bare(s);
        if !s.is_empty() {
            out.push((s.to_string(), id_of(s)));
        }
    };
    // 「arXiv: 2101.00001」：前缀和号连成一个
    for line in LABEL.replace_all(input, "$1$2:").lines() {
        for chunk in join_isbn(line).split_whitespace() {
            let mut from = 0;
            for (at, mark) in chunk.match_indices(MARKS) {
                let next = &chunk[at + mark.len()..];
                let one = bare(next.split(MARKS).next().unwrap_or_default());
                let before = bare(&chunk[from..at]);
                // 「10.5555/x，见附录」：编号后面有全角标点，再后面不管是什么都算完。括号里全是半角字的、
                // SICI 式 DOI 的结尾（`3.0.CO；2-2`）是编号自己的，只是写成了全角
                let own = if mark == "（" { next.split(['）', ')']).next().is_some_and(str::is_ascii) } else { before.to_ascii_uppercase().ends_with(".CO") && next.starts_with("2-") };
                let ended = !mark.is_ascii() && !own && whole(before) && id_of(before).is_some_and(|(kind, _)| kind != "url");
                // 后面还是网址、或用全角标点隔开的，前面的不管是什么都算完
                if ended || web(bare(next)) || ((!mark.is_ascii() && mark != "（" || whole(before)) && (id_of(one).is_some() || id_like(one))) {
                    add(&chunk[from..at]);
                    from = at + mark.len();
                }
            }
            add(&chunk[from..]);
        }
    }
    out
}

/// 去掉外面包的括号、引号、句末标点，和网址前面的「DOI:」
fn bare(s: &str) -> &str {
    let s = trim_tail(s.trim_start_matches(|c: char| ",，;；、。\"“'‘(（[【<《「".contains(c)));
    s.split_once(':').filter(|(label, link)| ["doi", "arxiv"].iter().any(|p| label.eq_ignore_ascii_case(p)) && link.starts_with("http")).map_or(s, |(_, link)| link)
}

/// 用空格断开的 ISBN 连成一段。没写着「ISBN」的，校验位对才算
fn join_isbn(line: &str) -> String {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(isbn:)?((?:97[89][\s-]*)?(?:\d[\s-]*){9}[\dx])").unwrap());
    let mut out = String::new();
    let (mut done, mut at) = (0, 0);
    while let Some(m) = RE.captures_at(line, at) {
        let (all, digits) = (m.get(0).unwrap(), m.get(2).unwrap());
        let joined: String = digits.as_str().split_whitespace().collect();
        let apart = !line[..all.start()].ends_with(|c: char| c.is_alphanumeric() || "/.-_=:".contains(c)) && !line[all.end()..].starts_with(|c: char| c.is_alphanumeric() || "/-_".contains(c));
        if apart && (m.get(1).is_some() || crate::metadata::isbn_checked(&joined).is_some()) {
            out.push_str(&line[done..digits.start()]);
            out.push_str(&joined);
            (done, at) = (all.end(), all.end());
        } else {
            at = all.start() + 1;
        }
    }
    out + &line[done..]
}

/// 看样子是个编号，只是写错了（校验位不对的 ISBN、多了数字的 arXiv 号）
fn id_like(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    let labelled = ["doi", "arxiv", "isbn"].iter().filter_map(|p| low.strip_prefix(p)).any(|rest| rest.trim_start_matches(':').starts_with(|c: char| c.is_ascii_digit()));
    labelled || (low.chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | 'x')) && text::normalize_isbn(&low).is_some())
}

/// 一个词是哪种标识：（`doi` / `arxiv` / `isbn` / `url`, 归一的号或原样的网址）
pub fn id_of(tok: &str) -> Option<(&'static str, String)> {
    let half = |doi: String| doi.chars().map(text::halfwidth).collect::<String>();
    let low = tok.to_ascii_lowercase();
    let scheme = if low.starts_with("doi.org/") || low.starts_with("arxiv.org/") { "https://" } else { "" };
    if !scheme.is_empty() || low.starts_with("http://") || low.starts_with("https://") {
        // 看主机名和路径：查询参数里夹着的（`?next=https://doi.org/…`）、后面跟的 `?utm_source=…` 都不算
        let Ok(u) = engine_web::check_url(&format!("{scheme}{tok}")) else { return Some(("url", tok.to_string())) };
        let host = u.host_str().unwrap_or_default().trim_start_matches("www.");
        let path = percent_decode(u.path().trim_matches('/'));
        let id = match host {
            "doi.org" | "dx.doi.org" => text::normalize_doi(&path).map(half).filter(|d| d.contains('/') && d.len() > 7).map(|d| ("doi", d)),
            _ if host == "arxiv.org" || host.ends_with(".arxiv.org") => {
                let id = path.split_once('/').filter(|(p, _)| ["abs", "pdf", "html"].contains(p)).map_or(path.as_str(), |(_, id)| id);
                arxiv_id(id.trim_end_matches(".pdf")).map(|a| ("arxiv", a))
            }
            _ => None,
        };
        return Some(id.unwrap_or_else(|| ("url", tok.to_string())));
    }
    if let Some(d) = text::normalize_doi(tok).map(half).filter(|d| d.contains('/') && d.len() > 7) {
        return Some(("doi", d));
    }
    // 旧式的号光写着（hep-th/9901001）太像别的东西，要带「arXiv」
    if let Some(a) = arxiv_id(tok).filter(|a| !a.contains('/') || low.starts_with("arxiv")) {
        return Some(("arxiv", a));
    }
    let isbn = low.strip_prefix("isbn:").or_else(|| low.strip_prefix("isbn")).unwrap_or(&low);
    crate::metadata::isbn_checked(isbn).map(|i| ("isbn", i))
}

/// 贴的字最多多长、最多几个编号：再多的多半不是贴来入库的
const MAX_TEXT: usize = 2_000_000;
const MAX_PIECES: usize = 200;

/// 贴的字 → 要进队列的几行。随手贴的话、混着别的字的一条都不收（交回空的）；写错了的编号跳过，全是写错的才报
pub fn jobs_of_text(input: &str) -> Result<Vec<NewJob>, String> {
    let t = input.trim();
    if t.chars().count() > MAX_TEXT {
        return Ok(Vec::new());
    }
    if let Some(f) = crate::import::formats::detect_format("", t)
        && f != crate::import::formats::Format::CslJson
    {
        return records_of("贴的", t);
    }
    let pieces = pieces(t);
    if pieces.is_empty() || pieces.len() > MAX_PIECES || pieces.iter().any(|(s, id)| id.is_none() && !id_like(s)) {
        return Ok(Vec::new());
    }
    let mut out: Vec<NewJob> = Vec::new();
    let mut seen = HashSet::new();
    for (_, id) in pieces {
        // 编号不分大小写；网址只有主机名不分
        if let Some((kind, id)) = id
            && seen.insert((kind, if kind == "url" { url_key(&id).unwrap_or_else(|| id.clone()) } else { id.to_lowercase() }))
        {
            let mut found = Found::default();
            match kind {
                "doi" => found.doi = Some(id.clone()),
                "arxiv" => found.arxiv = Some(id.clone()),
                "isbn" => found.isbn = Some(id.clone()),
                _ => {}
            }
            let label = match kind {
                "doi" => format!("DOI {id}"),
                "arxiv" => format!("arXiv {id}"),
                "isbn" => format!("ISBN {id}"),
                _ => id.clone(),
            };
            out.push(NewJob { kind: kind.into(), source: id, label, found, ..Default::default() });
        }
    }
    if out.is_empty() {
        return Err("认不出 DOI、ISBN、arXiv 号或网址。".into());
    }
    Ok(out)
}

/// 拖进来的字节：PDF 暂存进数据目录的 intake/（入库后删），BibTeX / RIS 直接读成记录。交回要进队列的几行（不碰库：
/// 暂存、读都在库锁外面做，再 `enqueue_all`；进不了队列的暂存文件下次启动时 `sweep_staged` 删）
pub fn upload_jobs(intake_dir: &Path, name: &str, bytes: &[u8]) -> Result<Vec<NewJob>, String> {
    let name = name.trim();
    let name = Path::new(name).file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| "未命名".into());
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!("「{name}」超过 200 MB，没收。"));
    }
    let ext = crate::paths::extension_lowercase(Path::new(&name));
    let jobs = match ext.as_str() {
        "pdf" => {
            if !bytes.starts_with(b"%PDF") && !bytes.windows(4).take(1024).any(|w| w == b"%PDF") {
                return Err(format!("「{name}」不是 PDF。"));
            }
            std::fs::create_dir_all(intake_dir).map_err(|e| format!("暂存不了：{e}"))?;
            let staged = intake_dir.join(format!("{}.pdf", new_uid()?));
            std::fs::write(&staged, bytes).map_err(|e| format!("暂存不了：{e}"))?;
            vec![NewJob { kind: "pdf".into(), source: name.clone(), label: name.clone(), staged: Some(staged.display().to_string()), file_size: Some(bytes.len() as i64), ..Default::default() }]
        }
        "bib" | "ris" => {
            let text = String::from_utf8(bytes.to_vec()).map_err(|_| format!("「{name}」不是 UTF-8 编码。"))?;
            records_of(&name, &text)?
        }
        _ => vec![NewJob { kind: "file".into(), source: name.clone(), label: name.clone(), skip: Some("只收 PDF、BibTeX、RIS。".into()), ..Default::default() }],
    };
    Ok(jobs)
}

// ---------------- 认标识 ----------------

pub static ARXIV_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)arxiv(?:\.org)?\s*[:/]?\s*(?:abs/|pdf/)?\s*(\d{4}\.\d{4,5}(?:v\d+)?|[a-z][a-z\-]+(?:\.[a-z]{2})?/\d{7}(?:v\d+)?)(?:\D|$)").expect("arXiv 的正则")
});
pub static ARXIV_ID: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^(?:arxiv\s*[:/]?\s*)?((?:\d{4}\.\d{4,5}|[a-z][a-z\-]+(?:\.[a-z]{2})?/\d{7})(?:v\d+)?)$").expect("arXiv 号的正则"));
pub static ISBN_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)ISBN(?:-1[03])?\s*[:：]?\s*([0-9][0-9\- ]{8,16}[0-9Xx])").expect("ISBN 的正则"));

/// 字里的 arXiv 号（带「arXiv」字样的；新旧两种写法；去掉版本号；数字多出来的是写错了，不截短）
pub fn arxiv_in(s: &str) -> Option<String> {
    ARXIV_RE.captures(s).and_then(|c| c.get(1)).map(|m| net::arxiv_base(m.as_str()))
}

/// 整个就是一个 arXiv 号（带不带「arXiv:」、版本号都行；后面多出别的不认），去掉版本号。从大段字里找用 [`arxiv_in`]
pub fn arxiv_id(s: &str) -> Option<String> {
    arxiv_versioned(s).map(net::arxiv_base)
}

/// 同 [`arxiv_id`]，留着版本号
pub fn arxiv_versioned(s: &str) -> Option<&str> {
    ARXIV_ID.captures(s.trim()).and_then(|c| c.get(1)).map(|m| m.as_str())
}

/// 普通网页的网址里，这一页自己的（DOI, arXiv）：路径里的，和期刊常用的 `?id=10.…`、`?doi=10.…`。
/// 别的查询参数（搜索词、要跳去的网址）和 `#…` 不算
pub fn ids_of_url(url: &str) -> (Option<String>, Option<String>) {
    let Ok(u) = engine_web::check_url(url) else { return (None, None) };
    let path = percent_decode(u.path());
    let doi = find_doi(&path).or_else(|| u.query_pairs().find(|(k, v)| (k.eq_ignore_ascii_case("id") || k.eq_ignore_ascii_case("doi")) && v.starts_with("10.")).and_then(|(_, v)| find_doi(&v)));
    let arxiv = path.to_ascii_lowercase().rfind("arxiv").and_then(|i| arxiv_id(path[i..].trim_end_matches('/')));
    (doi.and_then(|d| text::normalize_doi(&d)), arxiv)
}

/// 字里的（DOI, arXiv, ISBN）
pub fn ids_in(s: &str) -> (Option<String>, Option<String>, Option<String>) {
    let doi = find_doi(s).and_then(|d| text::normalize_doi(&d));
    let arxiv = arxiv_in(s);
    let isbn = ISBN_RE.captures_iter(s).filter_map(|c| c.get(1)).find_map(|m| crate::metadata::isbn_checked(&m.as_str().replace(' ', "")));
    (doi, arxiv, isbn)
}

