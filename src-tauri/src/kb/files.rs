//! 本机文件种进知识库（1.3.0 第 3 期，`decisions/0044`）：txt、Markdown、RTF、字幕交 engine-txt，存下的网页（.html）交 engine-web
//! 取正文，Word 用 Pith 的 docx-engine 读段落（.doc 先用系统的 `textutil` 转成 .docx；engine-word 接进来时整块换）。
//!
//! - 文件按 SHA-256 存一份进 `数据目录/kb/files/`（只读，`Snapshots`），原文件不动；`kb_files` 记原路径、格式、元数据。
//! - 一份文件一份材料（`source_kind = file`、`source_ref = kb_files.id`）。再种同一条路径、文件改过了：同一份材料更新，块按引擎的
//!   编号（`anchor`）对回，没改的块 id 不变；同样的内容（哪条路径都一样）：就是那一份，放进这个库。
//! - 块：文本类用 engine-txt 的单元和切块（标题单独一块，正文每块不超过 `CHUNK_CHARS` 字），存下的网页一段一块；每块记引擎的编号
//!   和 Pith 写法的位置（`label`：「〈小标题〉第 3 段」「第 120–135 行」「00:12:03–00:12:30」）。
//! - 读文件、切块在锁外面做（`read`），存在锁里做（`plant`）。材料的块只由种进来、再种一次写；别处重切时留着原来的块。
//! - 给模型的「文件」一组工具（engine-txt 的 `txt_*`）读的也是存进来的那一份：`FILE-3`（3 是 `kb_files.id`），只放行 engine-txt 认的格式。
//! - 1.3.0 第 4 期：EPUB 先解析成书（`concept_texts`，概念研究也能打开），材料是「全文」（`source_kind = concept_text`），
//!   `kb_files.meta.text` 记那份书；再种一次同一条路径就重新解析那一份（`concept::reparse`）。图片是第十一种材料「图片」
//!   （`kb::images`：本机识别图里的字）；EPUB 的插图、Markdown 里插的本机图记在它所在的那一块后面。
//! - 1.3.0 第 5 期：本机 PDF（只进知识库、只看不标注）：存一份、后台读字（扫描页本机识别，`pdf::index` 也读 `kb_files` 里的 PDF），
//!   读完了按页切块（`kb::pdf::on_pdf_ready`，块没有附件、有物理页码）。和文献库里的哪份 PDF 内容一样：就种那一份（能标注），
//!   本机文件记着是哪个附件（`attachment_id`）；「导入文献库」以后也这样记（`kb::to_library`）。同样的内容在另一条路径：
//!   记一行指回那一份（`meta.alias`），再导文件夹时认得出。文件夹（`kb::folders`）一份一份调这里。

use std::path::{Path, PathBuf};

use engine_txt::{Loc, UnitKind};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};

use super::images::NewImage;
use super::passages::Block;
use super::store::{self, Material};
use crate::common::err;
use crate::research::snapshot::Snapshots;

/// 材料的来源种类
pub const SOURCE: &str = "file";
/// 文本类每块最多几个字（不算空白）
pub const CHUNK_CHARS: usize = 600;

/// 存进来的文件放在哪
pub fn store_at(root: &Path) -> Snapshots {
    Snapshots::at(root.join("kb").join("files"))
}

/// 认得的格式（按扩展名）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Text,
    Markdown,
    Rtf,
    Subtitles,
    Html,
    Docx,
    Doc,
    Epub,
    Image,
    Pdf,
}

/// 本机 PDF 最大多大（别的格式照 engine-txt 的上限）
pub const MAX_PDF_BYTES: u64 = 512 * 1024 * 1024;

impl Format {
    pub const ALL: [Format; 10] = [Format::Text, Format::Markdown, Format::Rtf, Format::Subtitles, Format::Html, Format::Docx, Format::Doc, Format::Epub, Format::Image, Format::Pdf];

    /// 按扩展名认（界面「种进来 › 本机文件…」的面板照这一份列，`ipc.ts` 的 `KB_FILE_EXTENSIONS`）
    pub fn of(name: &str) -> Option<Format> {
        let ext = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
        Some(match ext.as_str() {
            "txt" | "text" => Format::Text,
            "md" | "markdown" | "mdown" | "mkd" => Format::Markdown,
            "rtf" => Format::Rtf,
            "srt" | "vtt" => Format::Subtitles,
            "html" | "htm" | "xhtml" => Format::Html,
            "docx" => Format::Docx,
            "doc" => Format::Doc,
            "epub" => Format::Epub,
            "pdf" => Format::Pdf,
            e if super::images::EXTENSIONS.contains(&e) => Format::Image,
            _ => return None,
        })
    }

    pub fn key(self) -> &'static str {
        match self {
            Format::Text => "txt",
            Format::Markdown => "markdown",
            Format::Rtf => "rtf",
            Format::Subtitles => "subtitles",
            Format::Html => "html",
            Format::Docx => "docx",
            Format::Doc => "doc",
            Format::Epub => "epub",
            Format::Image => "image",
            Format::Pdf => "pdf",
        }
    }

    pub fn from_key(k: &str) -> Option<Format> {
        Format::ALL.into_iter().find(|f| f.key() == k)
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Text => "纯文本",
            Format::Markdown => "Markdown",
            Format::Rtf => "RTF",
            Format::Subtitles => "字幕",
            Format::Html => "存下的网页",
            Format::Docx | Format::Doc => "Word",
            Format::Epub => "EPUB",
            Format::Image => "图片",
            Format::Pdf => "PDF",
        }
    }

    /// 最大多大
    pub fn max_bytes(self) -> u64 {
        if self == Format::Pdf { MAX_PDF_BYTES } else { engine_txt::DEFAULT_MAX_BYTES }
    }

    /// 材料的种类：存下的网页是网页快照，EPUB 是全文（解析好的书），PDF 是全文（读完了一大半页是识别的改成扫描件），图片是图片，别的是本机文件
    pub fn kind(self) -> &'static str {
        match self {
            Format::Html => "web",
            Format::Epub | Format::Pdf => "full",
            Format::Image => "image",
            _ => "file",
        }
    }

    /// engine-txt 读得了（「文件」一组工具只放行这些）
    pub fn txt(self) -> bool {
        matches!(self, Format::Text | Format::Markdown | Format::Rtf | Format::Subtitles | Format::Epub)
    }
}

/// 读好、切好的一份（锁外面做的）
#[derive(Clone, Debug)]
pub struct Read {
    pub path: PathBuf,
    pub name: String,
    pub format: Format,
    pub bytes: Vec<u8>,
    pub sha256: String,
    pub ext: String,
    pub modified: Option<String>,
    pub title: String,
    pub meta: Value,
    pub blocks: Vec<Block>,
    /// 图（EPUB 的插图、Markdown 里插的本机图、图片文件自己）
    pub images: Vec<NewImage>,
    /// EPUB 解析好的书（存进 `concept_texts`）
    pub book: Option<Box<(concept_engine::text::Text, crate::concept::store::Meta)>>,
}

/// 读好的一份的内容（`parse` 交回）
pub struct Parsed {
    pub title: String,
    pub meta: Value,
    pub blocks: Vec<Block>,
    pub images: Vec<NewImage>,
    pub book: Option<Box<(concept_engine::text::Text, crate::concept::store::Meta)>>,
}

/// 读一个本机文件：认格式、读、切块
pub fn read(path: &Path) -> Result<Read, String> {
    // 记的是真实路径（/var 和 /private/var 这类）：再导文件夹时按路径认得出
    let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let path = real.as_path();
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
    let format = Format::of(&name).ok_or_else(|| format!("「{name}」不是认得的格式（txt、Markdown、RTF、字幕、存下的网页、Word、EPUB、PDF、图片）。"))?;
    let meta = std::fs::metadata(path).map_err(|e| format!("「{name}」读不了：{e}"))?;
    if meta.is_dir() {
        return Err(format!("「{name}」是文件夹。"));
    }
    if meta.len() > format.max_bytes() {
        return Err(format!("「{name}」太大了（超过 {} MB）。", format.max_bytes() / 1024 / 1024));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("「{name}」读不了：{e}"))?;
    let modified = meta.modified().ok().map(iso);
    let p = parse(format, &bytes, &name, path.parent())?;
    // 书、图片、PDF 可以没有块（书的块从解析好的书来；图里可能没认出字；PDF 后台读完了才切）
    if !matches!(format, Format::Epub | Format::Image | Format::Pdf) && p.blocks.iter().all(|b| b.text.trim().is_empty()) {
        return Err(format!("「{name}」里没有读出文字。"));
    }
    let ext = Path::new(&name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    Ok(Read { path: path.to_path_buf(), name, format, sha256: zotero_import::util::sha256_hex(&bytes), bytes, ext, modified, title: p.title, meta: p.meta, blocks: p.blocks, images: p.images, book: p.book })
}

pub fn iso(t: std::time::SystemTime) -> String {
    let secs = t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    rusqlite::Connection::open_in_memory()
        .and_then(|c| c.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch')", [secs], |r| r.get(0)))
        .unwrap_or_default()
}

fn stem(name: &str) -> String {
    Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or(name).trim().to_string()
}

/// 按格式读字节。`dir` 是原文件所在的文件夹（Markdown 里插的本机图按它找）
pub fn parse(format: Format, bytes: &[u8], name: &str, dir: Option<&Path>) -> Result<Parsed, String> {
    let plain = |(title, meta, blocks): (String, Value, Vec<Block>)| Parsed { title, meta, blocks, images: Vec::new(), book: None };
    match format {
        Format::Text | Format::Markdown | Format::Rtf | Format::Subtitles => {
            let doc = engine_txt::from_bytes(bytes, Some(name), &engine_txt::Options::default()).map_err(|e| format!("「{name}」读不了：{e}"))?;
            let title = doc.meta.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| stem(name));
            let meta = json!({
                "format": doc.format.label(),
                "encoding": doc.meta.encoding.as_ref().map(|e| e.label()),
                "creators": doc.meta.creators,
                "lines": doc.meta.lines,
                "chars": doc.chars(),
                "outlineGuessed": doc.meta.outline_guessed,
            });
            let (blocks, anchors) = doc_blocks_mapped(&doc);
            let images = if format == Format::Markdown { markdown_images(&doc, &anchors, dir) } else { Vec::new() };
            Ok(Parsed { title, meta, blocks, images, book: None })
        }
        Format::Html => html(bytes, name).map(plain),
        Format::Docx => docx(bytes, name).map(plain),
        Format::Doc => docx(&doc_to_docx(bytes, name)?, name).map(plain),
        Format::Epub => epub(bytes, name),
        Format::Image => image(bytes, name),
        Format::Pdf => pdf(bytes, name),
    }
}

/// PDF：这里只认出几页、标题（PDF 属性里像样的题名，不然用文件名）；字由后台读（扫描页本机识别），读完了切块
fn pdf(bytes: &[u8], name: &str) -> Result<Parsed, String> {
    let doc = engine_pdf::Document::from_bytes(bytes).map_err(|e| match e {
        engine_pdf::Error::Locked | engine_pdf::Error::WrongPassword => format!("「{name}」加了打开密码，读不了。在「预览」里去掉密码另存一份再种。"),
        e => format!("「{name}」打不开：{e}"),
    })?;
    let info = doc.info();
    let title = info.title.as_deref().map(str::trim).filter(|t| pdf_title_usable(t)).map(str::to_string).unwrap_or_else(|| stem(name));
    let meta = json!({ "format": "PDF", "pages": doc.page_count(), "title": info.title, "author": info.author });
    Ok(Parsed { title, meta, blocks: Vec::new(), images: Vec::new(), book: None })
}

/// PDF 属性里的题名能不能当标题：排版软件常写成文件名、「Microsoft Word - 某某.docx」「untitled」
pub fn pdf_title_usable(t: &str) -> bool {
    let low = t.to_lowercase();
    // 出版社排版系统写的编号（「S0008423915001080jra 791..813」，1.3.0 第 6 期在真文件里看到）：一串 6 位以上的数字、DOI
    let id_like = t.split(|c: char| !c.is_ascii_digit()).any(|run| run.len() >= 6) || low.starts_with("doi") || low.starts_with("10.");
    t.chars().count() >= 4
        && !id_like
        && !low.starts_with("microsoft word")
        && !low.starts_with("untitled")
        && !low.starts_with("无标题")
        && ![".doc", ".docx", ".pdf", ".tex", ".dvi", ".indd", ".qxd", ".wpd"].iter().any(|e| low.ends_with(e))
}

/// Markdown 里插的本机图（`![说明](相对路径)`）：照原文件的文件夹找，记在它所在的那一块后面。网上的图不下载
fn markdown_images(doc: &engine_txt::Document, anchors: &[Option<String>], dir: Option<&Path>) -> Vec<NewImage> {
    let Some(dir) = dir else { return Vec::new() };
    let mut out = Vec::new();
    for (i, u) in doc.units.iter().enumerate() {
        for l in u.links.iter().filter(|l| l.kind == engine_txt::LinkKind::Image) {
            let target = l.target.trim();
            if target.is_empty() || target.contains("://") || target.starts_with("data:") || !super::images::EXTENSIONS.iter().any(|e| target.to_ascii_lowercase().ends_with(&format!(".{e}"))) {
                continue;
            }
            let rel = target.replace("%20", " ");
            let path = if Path::new(&rel).is_absolute() { PathBuf::from(&rel) } else { dir.join(&rel) };
            let got = std::fs::metadata(&path).ok().filter(|m| m.is_file() && m.len() <= 20 * 1024 * 1024).and_then(|_| std::fs::read(&path).ok());
            out.push(NewImage { anchor: anchors.get(i).cloned().flatten(), seq: None, src: target.to_string(), caption: l.text.clone(), error: got.is_none().then(|| "图的文件没找到".to_string()), bytes: got });
        }
    }
    out
}

/// EPUB：先解析成书（概念研究的读法，读 EPUB 交给 engine-txt），书的块从解析好的书来；插图记在它所在的那一段后面
fn epub(bytes: &[u8], name: &str) -> Result<Parsed, String> {
    let (text, meta) = crate::concept::commands::parse_epub(bytes).map_err(|e| format!("「{name}」读不了：{e}"))?;
    let title = if text.title.trim().is_empty() { stem(name) } else { text.title.clone() };
    let info = json!({ "format": "EPUB", "creators": meta.creators, "identifiers": meta.identifiers, "language": text.language, "paragraphs": text.paragraphs.len() });
    // 插图：引擎的单元带着它的图；单元的字对上书里的哪一段（段落和块一个对一个，注释标记去掉了），图就跟在那一段后面
    let mut images = Vec::new();
    if let Ok(doc) = engine_txt::from_bytes(bytes, Some("book.epub"), &engine_txt::Options::default()) {
        let norm = |s: &str| s.chars().filter(|c| !c.is_whitespace()).take(24).collect::<String>();
        let mut at = 0usize;
        let mut last: Option<i64> = None;
        for u in &doc.units {
            if u.images.is_empty() && u.text.trim().is_empty() {
                continue;
            }
            let key = norm(&u.text);
            if !key.is_empty()
                && let Some(i) = text.paragraphs[at..].iter().position(|p| norm(&p.text) == key || (key.chars().count() >= 6 && norm(&p.text).starts_with(&key)))
            {
                at += i;
                last = Some(text.paragraphs[at].seq as i64);
            }
            for im in &u.images {
                let got = engine_txt::epub_entry(bytes, &im.src);
                let caption = if im.alt.trim().is_empty() || im.alt.chars().count() <= 4 { u.text.chars().take(120).collect::<String>() } else { im.alt.clone() };
                out_push(&mut images, last, &im.src, caption, got.map_err(|e| e.to_string()));
            }
        }
    }
    Ok(Parsed { title, meta: info, blocks: Vec::new(), images, book: Some(Box::new((text, meta))) })
}

fn out_push(images: &mut Vec<NewImage>, seq: Option<i64>, src: &str, caption: String, got: Result<Vec<u8>, String>) {
    let (bytes, error) = match got {
        Ok(b) => (Some(b), None),
        Err(e) => (None, Some(e)),
    };
    images.push(NewImage { anchor: None, seq, src: src.to_string(), caption: caption.trim().to_string(), bytes, error });
}

/// 图片：本机识别图里的字，切成块（位置是识别出的第几行）；图自己记在材料上
fn image(bytes: &[u8], name: &str) -> Result<Parsed, String> {
    let (usable, _) = super::images::usable(bytes).map_err(|e| format!("「{name}」{e}"))?;
    let text = super::images::ocr(&usable).unwrap_or_default();
    let blocks = if text.is_empty() {
        Vec::new()
    } else {
        engine_txt::from_bytes(text.as_bytes(), Some("识别出的字.txt"), &engine_txt::Options::default()).map(|d| doc_blocks(&d)).unwrap_or_default()
    };
    let meta = json!({ "format": "图片", "ocrChars": text.chars().filter(|c| !c.is_whitespace()).count() });
    let images = vec![NewImage { src: name.to_string(), caption: String::new(), bytes: Some(bytes.to_vec()), ..Default::default() }];
    Ok(Parsed { title: stem(name), meta, blocks, images, book: None })
}

/// engine-txt 读好的文档切成块：标题单独一块（不进检索），正文每块不超过 `CHUNK_CHARS` 字，块记引擎的编号和位置
pub fn doc_blocks(doc: &engine_txt::Document) -> Vec<Block> {
    doc_blocks_mapped(doc).0
}

/// 同上，另交回每个单元落在哪一块（块的编号），记图用
pub fn doc_blocks_mapped(doc: &engine_txt::Document) -> (Vec<Block>, Vec<Option<String>>) {
    let mut out = Vec::new();
    let mut of_unit: Vec<Option<String>> = vec![None; doc.units.len()];
    for ch in doc.chunks(CHUNK_CHARS) {
        let start = out.len();
        let texted: Vec<usize> = (ch.units.clone()).filter(|i| doc.units[*i].chars() > 0).collect();
        let head = texted.first().copied().filter(|i| ch.part.is_none() && matches!(doc.units[*i].kind, UnitKind::Heading { .. }));
        let Some(h) = head else {
            out.push(body(&ch.text, &ch.key, &ch.start, &ch.end));
            for i in ch.units.clone() {
                of_unit[i].get_or_insert_with(|| ch.key.clone());
            }
            continue;
        };
        let hu = &doc.units[h];
        let title = heading_text(hu);
        out.push(Block { role: "heading".into(), unit_label: scope_of(&hu.loc), text: title, anchor: Some(hu.key.clone()), loc: label(&hu.loc, &hu.loc), ..Block::default() });
        let rest: Vec<usize> = texted.into_iter().filter(|i| *i != h).collect();
        if let (Some(&first), Some(&last)) = (rest.first(), rest.last()) {
            let text = rest.iter().map(|i| doc.units[*i].text.trim()).collect::<Vec<_>>().join("\n\n");
            let (a, b) = (&doc.units[first], &doc.units[last]);
            out.push(body(&text, &a.key, &a.locate(0..0), &b.locate(b.text.len()..b.text.len())));
        }
        // 这一块里的单元记到最后放进去的那一块（标题自己那块之后是正文那块）
        let last = out.last().and_then(|b: &Block| b.anchor.clone());
        for i in ch.units.clone() {
            if of_unit[i].is_none() {
                of_unit[i] = if out.len() > start { last.clone() } else { None };
            }
        }
    }
    (out, of_unit)
}

fn body(text: &str, key: &str, start: &Loc, end: &Loc) -> Block {
    Block { role: "body".into(), unit_label: scope_of(start), text: text.trim().to_string(), anchor: Some(key.to_string()), loc: label(start, end), ..Block::default() }
}

/// 标题的字：Markdown 的单元是原文（带 `#`），去掉记号；认出章回的 txt 就是那一行
fn heading_text(u: &engine_txt::Unit) -> String {
    match &u.loc {
        Loc::Section { path, .. } if !path.is_empty() => path.last().cloned().unwrap_or_default(),
        _ => u.text.trim().trim_start_matches('#').trim().to_string(),
    }
}

/// 块在哪一节名下（目录、读整章按它）：标题路径、EPUB 的章
fn scope_of(loc: &Loc) -> String {
    match loc {
        Loc::Section { path, .. } => path.join(" › "),
        Loc::Epub { chapter, .. } => chapter.clone(),
        _ => String::new(),
    }
}

/// 起止两点的位置，Pith 的写法（和网页的「〈小标题〉第 3 段」一个样子）
pub fn label(a: &Loc, b: &Loc) -> String {
    match (a, b) {
        (Loc::Lines { first, .. }, Loc::Lines { last, .. }) => span("第 ", *first, *last, " 行"),
        (Loc::Section { path, paragraph: p, .. }, Loc::Section { paragraph: q, .. }) => {
            let head = if path.is_empty() { String::new() } else { format!("〈{}〉", path.join(" › ")) };
            if *q == 0 { head } else { format!("{head}{}", span("第 ", (*p).max(1), *q, " 段")) }
        }
        (Loc::Epub { file, chapter, paragraph: p, page: pa, .. }, Loc::Epub { paragraph: q, page: pb, .. }) => {
            let mut s = if chapter.is_empty() { file.rsplit('/').next().unwrap_or(file).to_string() } else { chapter.clone() };
            if *q > 0 {
                s.push_str(&span("第 ", (*p).max(1), *q, " 段"));
            }
            match (pa, pb) {
                (Some(x), Some(y)) if x != y => s.push_str(&format!(" · 第 {x}–{y} 页")),
                (Some(x), _) | (None, Some(x)) => s.push_str(&format!(" · 第 {x} 页")),
                _ => {}
            }
            s
        }
        (Loc::Cue { start_ms, .. }, Loc::Cue { end_ms, .. }) => {
            let (x, y) = (clock(*start_ms), clock(*end_ms));
            if x == y { x } else { format!("{x}–{y}") }
        }
        _ => a.label(),
    }
}

fn span(pre: &str, a: u32, b: u32, post: &str) -> String {
    if a == b { format!("{pre}{a}{post}") } else { format!("{pre}{a}–{b}{post}") }
}

/// 毫秒 → `00:12:03`
fn clock(ms: u64) -> String {
    let s = ms / 1000;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// 存下的网页：engine-web 取正文（网页里写着原来的网址就照它补全相对链接），一段一块
fn html(bytes: &[u8], name: &str) -> Result<(String, Value, Vec<Block>), String> {
    let opts = engine_web::ExtractOptions::default();
    let first = engine_web::extract(bytes, Some("text/html"), "", &opts).map_err(|e| format!("「{name}」读不了：{}", crate::net::message(&e)))?;
    let a = match first.page_url.as_deref() {
        Some(u) => engine_web::extract(bytes, Some("text/html"), u, &opts).unwrap_or(first),
        None => first,
    };
    if a.bot_check.is_some() {
        return Err(format!("「{name}」存下的是网站挡程序的验证页，不是正文。在浏览器里过了验证再存一次。"));
    }
    let blocks: Vec<Block> = a
        .blocks
        .iter()
        .filter(|b| !b.text.trim().is_empty())
        .map(|b| {
            let heading = b.kind == engine_web::BlockKind::Heading;
            let path = b.heading_path.join(" › ");
            Block { role: if heading { "heading".into() } else { "body".into() }, unit_label: path, text: b.text.trim().to_string(), anchor: Some(b.key.clone()), loc: if heading { String::new() } else { b.label() }, ..Block::default() }
        })
        .collect();
    let title = a.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| stem(name));
    let meta = json!({
        "pageUrl": a.page_url,
        "site": a.site,
        "byline": a.byline,
        "published": a.published,
        "encoding": a.encoding,
        "paper": a.paper.as_ref().map(|p| serde_json::to_value(p).unwrap_or(Value::Null)),
        "listing": a.listing,
    });
    Ok((title, meta, blocks))
}

/// Word：docx-engine 的段落 → engine-txt 的单元（标题是大纲级别有的段落，位置是标题路径 + 这一节第几段），再用引擎切块
fn docx(bytes: &[u8], name: &str) -> Result<(String, Value, Vec<Block>), String> {
    let pkg = docx_engine::package::Package::read(bytes).map_err(|e| format!("「{name}」这份 Word 读不了：{e}"))?;
    let outline = docx_engine::outline::read(&pkg).map_err(|e| format!("「{name}」这份 Word 读不了：{e}"))?;
    let mut path: Vec<(u8, String)> = Vec::new();
    let mut n = 0u32;
    let mut units = Vec::new();
    let mut headings = 0;
    for p in &outline.paragraphs {
        let text = p.text.trim();
        if text.is_empty() {
            continue;
        }
        let i = p.index as u32;
        let titles = |path: &[(u8, String)]| path.iter().map(|(_, t)| t.clone()).collect::<Vec<_>>();
        match p.outline_level.filter(|_| !p.in_table && text.chars().count() <= 120) {
            Some(level) => {
                path.retain(|(l, _)| *l < level);
                path.push((level, text.to_string()));
                n = 0;
                headings += 1;
                units.push(engine_txt::Unit::new(Loc::Section { path: titles(&path), paragraph: 0, first: i, last: i }, UnitKind::Heading { level }, text));
            }
            None => {
                n += 1;
                let kind = if p.numbered { UnitKind::ListItem } else { UnitKind::Paragraph };
                units.push(engine_txt::Unit::new(Loc::Section { path: titles(&path), paragraph: n, first: i, last: i }, kind, text));
            }
        }
    }
    let keys = engine_web::engine_core::stable_id::assign(units.iter().map(|u: &engine_txt::Unit| u.text.as_str()));
    for (u, k) in units.iter_mut().zip(keys) {
        u.key = k;
    }
    let doc = engine_txt::Document { format: engine_txt::Format::Text, meta: engine_txt::Meta::default(), outline: Vec::new(), units };
    let meta = json!({ "format": "Word", "paragraphs": outline.paragraphs.len(), "headings": headings, "tables": outline.tables, "figures": outline.figures });
    Ok((stem(name), meta, doc_blocks(&doc)))
}

/// 老的 .doc：系统的 `textutil` 转成 .docx（只在 Mac 上有）
fn doc_to_docx(bytes: &[u8], name: &str) -> Result<Vec<u8>, String> {
    let dir = std::env::temp_dir().join(format!("pith-doc-{}", crate::common::new_uid()?));
    std::fs::create_dir_all(&dir).map_err(|e| format!("「{name}」转不了：{e}"))?;
    let (src, dst) = (dir.join("in.doc"), dir.join("out.docx"));
    let done = std::fs::write(&src, bytes)
        .map_err(|e| e.to_string())
        .and_then(|_| std::process::Command::new("/usr/bin/textutil").args(["-convert", "docx", "-output"]).arg(&dst).arg(&src).output().map_err(|e| e.to_string()))
        .and_then(|o| if o.status.success() { std::fs::read(&dst).map_err(|e| e.to_string()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) });
    let _ = std::fs::remove_dir_all(&dir);
    done.map_err(|e| format!("「{name}」这份老的 Word（.doc）转不了：{e}"))
}

// ---------- 存 ----------

/// 种进来的结果
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Planted {
    pub name: String,
    /// new 新种的 / updated 文件改过了、更新了 / same 已经有同样的一份
    pub status: String,
    pub material: Option<Material>,
    pub error: Option<String>,
}

/// 一份本机文件的记录
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileRow {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub format: String,
    pub sha256: String,
    pub ext: String,
    pub bytes: i64,
    pub modified: Option<String>,
    pub meta: Value,
    /// 再导文件夹时发现原文件不在了（1.3.0 第 5 期）
    pub missing_at: Option<String>,
    /// 它是文献库里的哪个附件（本机 PDF 导入文献库以后、或者和文献库里的某份内容一样）
    pub attachment_id: Option<i64>,
}

fn file_row(r: &rusqlite::Row) -> rusqlite::Result<FileRow> {
    let meta: String = r.get(8)?;
    Ok(FileRow {
        id: r.get(0)?,
        path: r.get(1)?,
        name: r.get(2)?,
        format: r.get(3)?,
        sha256: r.get(4)?,
        ext: r.get(5)?,
        bytes: r.get(6)?,
        modified: r.get(7)?,
        meta: serde_json::from_str(&meta).unwrap_or(Value::Null),
        missing_at: r.get(9)?,
        attachment_id: r.get(10)?,
    })
}

const FILE_COLUMNS: &str = "id, path, name, format, sha256, ext, bytes, modified, meta, missing_at, attachment_id";

pub fn file(c: &Connection, id: i64) -> Result<Option<FileRow>, String> {
    c.query_row(&format!("SELECT {FILE_COLUMNS} FROM kb_files WHERE id = ?1"), [id], file_row).optional().map_err(err)
}

/// 一份材料的来源对应的本机文件：本机文件、种进来的 EPUB 解析成的书（`kb_files.meta.text`）、本机 PDF 导入文献库以后的附件
/// （`kb_files.attachment_id`）；别的是 None
pub fn of_source(c: &Connection, source_kind: Option<&str>, source_ref: Option<&str>) -> Result<Option<FileRow>, String> {
    match (source_kind, source_ref) {
        (Some(super::pdf::SOURCE), Some(a)) => c
            .query_row(&format!("SELECT {FILE_COLUMNS} FROM kb_files WHERE attachment_id = ?1 AND json_extract(meta, '$.alias') IS NULL ORDER BY id LIMIT 1"), [a], file_row)
            .optional()
            .map_err(err),
        (Some(SOURCE), Some(r)) => match r.parse::<i64>() {
            Ok(id) => file(c, id),
            Err(_) => Ok(None),
        },
        (Some("concept_text"), Some(uid)) => c
            .query_row(&format!("SELECT {FILE_COLUMNS} FROM kb_files WHERE format = 'epub' AND json_extract(meta, '$.text') = ?1 ORDER BY id LIMIT 1"), [uid], file_row)
            .optional()
            .map_err(err),
        _ => Ok(None),
    }
}

/// 一份材料的本机文件（不是种进来的本机文件是 None）
pub fn of_material(c: &Connection, material_uid: &str) -> Result<Option<FileRow>, String> {
    let m = store::material_get(c, material_uid)?;
    of_source(c, m.source_kind.as_deref(), m.source_ref.as_deref())
}

/// 一份本机文件是哪一份材料（EPUB 的是它解析成的书那一份；是文献库附件的，是那个附件的；指回另一份的，是那一份的）
pub fn material_of(c: &Connection, f: &FileRow) -> Result<Option<String>, String> {
    if let Some(a) = f.attachment_id {
        return store::by_source(c, super::pdf::SOURCE, &a.to_string());
    }
    if let Some(other) = f.meta["alias"].as_i64().filter(|o| *o != f.id) {
        return match file(c, other)? {
            Some(o) if o.meta["alias"].is_null() => material_of(c, &o),
            _ => Ok(None),
        };
    }
    match (f.format.as_str(), f.meta["text"].as_str()) {
        ("epub", Some(text)) => store::by_source(c, "concept_text", text),
        ("epub", None) => Ok(None),
        _ => store::by_source(c, SOURCE, &f.id.to_string()),
    }
}

/// 材料的副标题：「Markdown · 读书笔记.md」
fn sub_of(r: &Read) -> String {
    format!("{} · {}", r.format.label(), r.name)
}

/// 书的副标题（照「解析好的书」）：「作者 · 中文 · EPUB」
fn book_sub(t: &concept_engine::text::Text) -> String {
    let lang = match t.language.as_str() {
        "zh" => "中文",
        "en" => "英文",
        other => other,
    };
    [t.creators.first().map(String::as_str).unwrap_or(""), lang, "EPUB"].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ")
}

/// 存进知识库（在锁里、一个事务里调）。`root` 是数据目录：文件、图存在 `store_at(root)`（文件的那一份要先 `put` 进去），
/// EPUB 解析成的书存进 `concept_texts`（先做「导入前」备份，照概念研究）
pub fn plant(c: &Connection, root: &Path, r: &Read, kb: &str, now: &str) -> Result<Planted, String> {
    store::kb_id(c, kb)?;
    let path = r.path.to_string_lossy().to_string();
    let row = |sql: &str, v: &str| -> Result<Option<FileRow>, String> { c.query_row(&format!("SELECT {FILE_COLUMNS} FROM kb_files WHERE {sql} ORDER BY id LIMIT 1"), [v], file_row).optional().map_err(err) };
    // 原文件又在了：不再标「不在了」
    c.execute("UPDATE kb_files SET missing_at = NULL WHERE path = ?1", [&path]).map_err(err)?;
    let same = row("sha256 = ?1 AND json_extract(meta, '$.alias') IS NULL", &r.sha256)?;
    let by_path = row("path = ?1", &path)?;
    let done = |status: &str, uid: &str| -> Result<Planted, String> { Ok(Planted { name: r.name.clone(), status: status.into(), material: Some(store::material_link(c, uid, kb, now)?), error: None }) };
    // 同样的内容已经有了：就是那一份，放进这个库；这条路径还没记过就记一行指回它（再导文件夹时认得出）
    if let Some(f) = &same
        && let Some(uid) = material_of(c, f)?
    {
        match by_path.as_ref() {
            None => add_alias(c, &path, r, f, now)?,
            // 内容没变、只是动过（修改时间变了）：记下现在的，再导文件夹时不再算「改过」
            Some(b) if b.sha256 == r.sha256 => {
                c.execute("UPDATE kb_files SET bytes = ?2, modified = ?3 WHERE id = ?1", params![b.id, r.bytes.len() as i64, r.modified]).map_err(err)?;
            }
            // 这条路径以前是别的内容，现在和另一份一样了：这一行改成指回那一份
            Some(b) => {
                c.execute(
                    "UPDATE kb_files SET sha256 = ?2, bytes = ?3, modified = ?4, meta = json_set(meta, '$.alias', ?5), attachment_id = ?6, updated_at = ?7 WHERE id = ?1",
                    params![b.id, r.sha256, r.bytes.len() as i64, r.modified, f.id, f.attachment_id, now],
                )
                .map_err(err)?;
            }
        }
        return done("same", &uid);
    }
    // PDF：和文献库里的哪份内容一样，就种那一份（能标注），本机文件记着是哪个附件
    if r.format == Format::Pdf
        && let Some(att) = super::pdf::library_by_sha(c, &r.sha256)?
    {
        match &by_path {
            Some(f) => {
                c.execute(
                    "UPDATE kb_files SET name = ?2, format = 'pdf', sha256 = ?3, ext = ?4, bytes = ?5, modified = ?6, meta = ?7, attachment_id = ?8, updated_at = ?9 WHERE id = ?1",
                    params![f.id, r.name, r.sha256, r.ext, r.bytes.len() as i64, r.modified, r.meta.to_string(), att, now],
                )
                .map_err(err)?;
            }
            None => {
                c.execute(
                    "INSERT INTO kb_files (path, name, format, sha256, ext, bytes, modified, meta, added_at, updated_at, attachment_id) VALUES (?1, ?2, 'pdf', ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9)",
                    params![path, r.name, r.sha256, r.ext, r.bytes.len() as i64, r.modified, r.meta.to_string(), now, att],
                )
                .map_err(err)?;
            }
        }
        let existed = store::by_source(c, super::pdf::SOURCE, &att.to_string())?.is_some();
        let p = super::pdf::plant(c, &[att], kb, now)?;
        if let Some(m) = &p.material
            && m.passages > 0
            && let Ok(id) = store::material_id(c, &m.uid)
        {
            super::pdf::settle_kind(c, id, &r.sha256)?;
        }
        let m = p.material.map(|m| store::material_get(c, &m.uid)).transpose()?;
        return Ok(Planted { name: r.name.clone(), status: if existed { "same".into() } else { "library".into() }, material: m, error: None });
    }
    // 同一条路径、内容改了：更新同一份材料，块按编号对回（书：重新解析那一份；PDF：后台读完了按页换块）
    if let Some(f) = &by_path
        && let Some(uid) = material_of(c, f)?
    {
        // 已经导入文献库的本机 PDF：文献库里那份不换（要换在文献库里加附件）
        if f.attachment_id.is_some() {
            return Ok(Planted { name: r.name.clone(), status: "kept".into(), material: Some(store::material_link(c, &uid, kb, now)?), error: None });
        }
        let mut meta = r.meta.clone();
        if let Some(t) = f.meta.get("text") {
            meta["text"] = t.clone();
        }
        c.execute(
            "UPDATE kb_files SET name = ?2, format = ?3, sha256 = ?4, ext = ?5, bytes = ?6, modified = ?7, meta = ?8, updated_at = ?9 WHERE id = ?1",
            params![f.id, r.name, r.format.key(), r.sha256, r.ext, r.bytes.len() as i64, r.modified, meta.to_string(), now],
        )
        .map_err(err)?;
        let mid = store::material_id(c, &uid)?;
        match (&r.book, f.meta["text"].as_str()) {
            (Some(book), Some(text_uid)) => {
                let (t, m) = &**book;
                crate::concept::reparse::apply_in(c, &crate::concept::library::snapshots(root), text_uid, t, m, &r.sha256, String::new())?;
            }
            _ if r.format == Format::Pdf => {
                // 新的内容后台读完了才切（`on_pdf_ready`），旧的块先留着；已经读过的（别处种过同样的）现在就切
                c.execute("UPDATE kb_materials SET sub = ?2 WHERE id = ?1", params![mid, sub_of(r)]).map_err(err)?;
                pdf_blocks_now(c, mid, &r.sha256)?;
            }
            _ => {
                c.execute("UPDATE kb_materials SET sub = ?2, kind = ?3 WHERE id = ?1", params![mid, sub_of(r), r.format.kind()]).map_err(err)?;
                super::passages::write(c, mid, &r.blocks)?;
            }
        }
        super::images::replace(c, root, mid, &r.images)?;
        return done("updated", &uid);
    }
    let mut meta = r.meta.clone();
    let m = match &r.book {
        // 书：先存成解析好的书（概念研究也能打开），材料是全文，块从书来
        Some(book) => {
            let (t, bm) = &**book;
            let text_uid = crate::concept::commands::save_text_in(c, t, bm, None, None, &r.sha256, None)?;
            meta["text"] = json!(text_uid);
            Material { kb: kb.into(), kind: "full".into(), title: r.title.clone(), sub: book_sub(t), stage: 2, source_kind: Some("concept_text".into()), source_ref: Some(text_uid), ..Default::default() }
        }
        None => Material { kb: kb.into(), kind: r.format.kind().into(), title: r.title.clone(), sub: sub_of(r), stage: 0, ..Default::default() },
    };
    c.execute(
        "INSERT INTO kb_files (path, name, format, sha256, ext, bytes, modified, meta, added_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
        params![path, r.name, r.format.key(), r.sha256, r.ext, r.bytes.len() as i64, r.modified, meta.to_string(), now],
    )
    .map_err(err)?;
    let id = c.last_insert_rowid();
    let m = if r.book.is_some() { m } else { Material { source_kind: Some(SOURCE.into()), source_ref: Some(id.to_string()), ..m } };
    let saved = store::material_add(c, &m, now)?;
    if r.format == Format::Pdf {
        pdf_blocks_now(c, saved.id, &r.sha256)?;
    } else if r.book.is_none() {
        super::passages::write(c, saved.id, &r.blocks)?;
    }
    super::images::replace(c, root, saved.id, &r.images)?;
    let saved = store::material_get(c, &saved.uid)?;
    Ok(Planted { name: r.name.clone(), status: "new".into(), material: Some(saved), error: None })
}

/// 同样内容的另一条路径：记一行指回那一份（不另起材料）
fn add_alias(c: &Connection, path: &str, r: &Read, to: &FileRow, now: &str) -> Result<(), String> {
    let mut meta = r.meta.clone();
    if !meta.is_object() {
        meta = json!({});
    }
    meta["alias"] = json!(to.id);
    c.execute(
        "INSERT INTO kb_files (path, name, format, sha256, ext, bytes, modified, meta, added_at, updated_at, attachment_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?10)",
        params![path, r.name, r.format.key(), r.sha256, r.ext, r.bytes.len() as i64, r.modified, meta.to_string(), now, to.attachment_id],
    )
    .map_err(err)?;
    Ok(())
}

/// 本机 PDF：后台已经读完这份内容（别处种过、文献库里有同样的）就现在切块，不然等后台读完（`kb::pdf::on_pdf_ready`）
fn pdf_blocks_now(c: &Connection, material: i64, sha: &str) -> Result<(), String> {
    if let Some(blocks) = super::pdf::blocks_of(c, sha, None)? {
        super::passages::write(c, material, &blocks)?;
        super::pdf::settle_kind(c, material, sha)?;
    }
    Ok(())
}

/// 「打开原文件」：原来的路径还在就开它，不在了开存进来的那一份（只读）
pub fn open_target(c: &Connection, root: &Path, material_uid: &str) -> Result<PathBuf, String> {
    let f = of_material(c, material_uid)?.ok_or("这份材料不是本机文件。")?;
    let original = PathBuf::from(&f.path);
    if original.is_file() {
        return Ok(original);
    }
    store_at(root).original(&f.sha256, &f.ext)
}

// ---------- 给模型的「文件」一组工具（engine-txt 的 txt_*） ----------

/// 文件标识：`FILE-3`
pub fn file_id(id: i64) -> String {
    format!("FILE-{id}")
}

pub fn parse_file_id(s: &str) -> Option<i64> {
    let s = s.trim();
    let s = s.strip_prefix("FILE-").or_else(|| s.strip_prefix("file-")).unwrap_or(s);
    s.trim().parse().ok().filter(|n| *n > 0)
}

/// 一份材料给模型看的文件编号（engine-txt 读得了的本机文件、种进来的 EPUB 才有）：「FILE-3」
pub fn tool_id(c: &Connection, source_kind: Option<&str>, source_ref: Option<&str>) -> Result<Option<String>, String> {
    Ok(of_source(c, source_kind, source_ref)?.filter(|f| Format::from_key(&f.format).is_some_and(Format::txt)).map(|f| file_id(f.id)))
}

/// 给模型的（顺序固定：缓存的前缀里不能变）
pub const TOOL_NAMES: [&str; 4] = ["txt_info", "txt_outline", "txt_read", "txt_find"];

const FILE_NOTE: &str = "file 写知识库里本机文件的编号，如 FILE-3（kb_search、kb_read 给的）；只有 txt、Markdown、RTF、字幕、EPUB 有编号，Word、存下的网页、图片用 kb_read 读。";

fn kit() -> &'static engine_web::engine_core::call::Toolkit<()> {
    static KIT: std::sync::OnceLock<engine_web::engine_core::call::Toolkit<()>> = std::sync::OnceLock::new();
    KIT.get_or_init(|| {
        use engine_web::engine_core::overrides::{Override, Overrides};
        let mut o = Overrides::new();
        for spec in engine_txt::tools::manifest() {
            o.insert(spec.name.clone(), Override { description: Some(format!("{} {FILE_NOTE}", spec.description)), ..Default::default() });
        }
        engine_txt::tools::toolkit().with_overrides(&o).expect("txt 工具的覆盖和清单对不上")
    })
}

pub fn tool_spec(name: &str) -> Option<engine_web::engine_core::tool::ToolSpec> {
    kit().manifest().iter().find(|s| s.name == name).cloned()
}

/// 参数（JSON Schema，照引擎的清单）
pub fn tool_params(name: &str) -> Value {
    tool_spec(name).map(|s| s.params).unwrap_or_else(|| json!({ "type": "object" }))
}

/// 「文件」一组工具能读哪些：`FILE-3` → 存进来的那一份（只放行知识库里 engine-txt 认的格式）
pub struct KbFiles<'a> {
    pub resolve: &'a (dyn Fn(i64) -> Result<PathBuf, String> + Send + Sync),
}

impl KbFiles<'_> {
    fn path(&self, id: &str) -> Result<PathBuf, engine_web::engine_core::call::ToolError> {
        use engine_web::engine_core::call::ToolError;
        let n = parse_file_id(id).ok_or_else(|| ToolError::new("file_not_allowed", "file 要写知识库里本机文件的编号，如 FILE-3。", "先用 kb_search 找到材料，或 kb_search 不给搜索词列出材料，它会写编号。", false))?;
        (self.resolve)(n).map_err(|e| ToolError::new("file_not_allowed", e, "用 kb_search、kb_read 给的 FILE 编号。", false))
    }
}

impl engine_web::engine_core::call::Files for KbFiles<'_> {
    fn read(&self, path: &str) -> Result<Vec<u8>, engine_web::engine_core::call::ToolError> {
        let p = self.path(path)?;
        std::fs::read(&p).map_err(|_| engine_web::engine_core::call::ToolError::new("file_unreadable", "这份文件存进来的那一份读不了。", "告诉站主这份材料的文件可能丢了，再种一次。", false))
    }

    fn local_path(&self, path: &str) -> Option<PathBuf> {
        self.path(path).ok()
    }
}

/// 存进来的那一份的路径（只放行 engine-txt 认的格式）。文件名用原来的（引擎按扩展名认格式）
pub fn tool_file(c: &Connection, root: &Path, id: i64) -> Result<PathBuf, String> {
    let f = file(c, id)?.ok_or_else(|| format!("知识库里没有 {}。", file_id(id)))?;
    let format = Format::from_key(&f.format).ok_or_else(|| format!("{} 的格式不认得。", file_id(id)))?;
    if !format.txt() {
        return Err(format!("{} 是{}，txt_* 读不了；用 kb_read 读它的段落。", file_id(id), format.label()));
    }
    if material_of(c, &f)?.is_none() {
        return Err(format!("{} 已经不在知识库里了。", file_id(id)));
    }
    store_at(root).original(&f.sha256, &f.ext)
}

/// 调一个 txt_* 工具：交回给模型看的文字
pub fn call_tool(name: &str, input: &Value, resolve: &(dyn Fn(i64) -> Result<PathBuf, String> + Send + Sync)) -> Result<String, String> {
    use engine_web::engine_core::call::{Ctx, Prices};
    if !TOOL_NAMES.contains(&name) {
        return Err(format!("没有叫 {name} 的工具。"));
    }
    let files = KbFiles { resolve };
    let cancel = engine_web::engine_core::Cancel::new();
    let keys = crate::research::tavily::TavilyKey(None);
    let prices = Prices::new();
    let progress = |_| {};
    let ctx = Ctx { cancel: &cancel, keys: &keys, files: &files, approve: &crate::research::tavily::Never, prices: &prices, progress: &progress };
    let out = kit().call(name, input, &ctx).map_err(|e| if e.hint.trim().is_empty() { e.message.clone() } else { format!("{}（{}）", e.message, e.hint) })?;
    Ok(out.text)
}
