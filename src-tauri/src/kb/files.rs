//! 原地读取 Studio 的文件。EPUB 解析成书，PDF 交给后台读字。
use std::path::{Path, PathBuf};

use engine_txt::{Loc, UnitKind};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};

use super::images::NewImage;
use super::passages::Block;
use super::store::{self, Material};
use crate::common::err;
use crate::studio::Studio;

/// 材料的来源种类
pub const SOURCE: &str = "file";
/// 文本类每块最多几个字（不算空白）
pub const CHUNK_CHARS: usize = 600;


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
    /// 表格（2.0.3）：CSV、TSV、XLSX、XLS、ODS……交给 engine-excel（`kb::tables`）
    Table,
}

/// 本机 PDF 最大多大（别的格式照 engine-txt 的上限）
pub const MAX_PDF_BYTES: u64 = 512 * 1024 * 1024;

impl Format {
    pub const ALL: [Format; 11] = [Format::Text, Format::Markdown, Format::Rtf, Format::Subtitles, Format::Html, Format::Docx, Format::Doc, Format::Epub, Format::Image, Format::Pdf, Format::Table];

    /// 按扩展名认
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
            e if super::tables::EXTENSIONS.contains(&e) => Format::Table,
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
            Format::Table => "table",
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
            Format::Table => "表格",
        }
    }

    /// 最大多大
    pub fn max_bytes(self) -> u64 {
        match self {
            Format::Pdf => MAX_PDF_BYTES,
            Format::Table => super::tables::MAX_BYTES,
            _ => engine_txt::DEFAULT_MAX_BYTES,
        }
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

    /// engine-txt 读得了
    pub fn txt(self) -> bool {
        matches!(self, Format::Text | Format::Markdown | Format::Rtf | Format::Subtitles | Format::Epub)
    }

    /// 对话里的引擎工具读得了（2.0.0：txt_*、word_*，PDF 的 pdf_*；2.0.3：表格的 excel_*）：只有这些给模型 `FILE-3` 编号、放行
    pub fn engine(self) -> bool {
        self.txt() || matches!(self, Format::Docx | Format::Pdf | Format::Table)
    }
}

/// 读好、切好的一份（锁外面做的）
#[derive(Clone, Debug)]
pub struct Read {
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
pub fn read(path: &Path, known_sha: Option<&str>) -> Result<Option<Read>, String> {
    // 记的是真实路径（/var 和 /private/var 这类）：再导文件夹时按路径认得出
    let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let path = real.as_path();
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
    let format = Format::of(&name).ok_or_else(|| format!("「{name}」不是认得的格式（txt、Markdown、RTF、字幕、存下的网页、Word、EPUB、PDF、图片、表格）。"))?;
    let meta = std::fs::metadata(path).map_err(|e| format!("「{name}」读不了：{e}"))?;
    if meta.is_dir() {
        return Err(format!("「{name}」是文件夹。"));
    }
    if meta.len() > format.max_bytes() {
        return Err(format!("「{name}」太大了（超过 {} MB）。", format.max_bytes() / 1024 / 1024));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("「{name}」读不了：{e}"))?;
    let modified = meta.modified().ok().map(iso);
    let sha256 = zotero_import::util::sha256_hex(&bytes);
    if known_sha == Some(sha256.as_str()) {
        return Ok(None);
    }
    let p = parse(format, &bytes, &name, path.parent())?;
    // 书、图片、PDF 可以没有块（书的块从解析好的书来；图里可能没认出字；PDF 后台读完了才切）
    if !matches!(format, Format::Epub | Format::Image | Format::Pdf) && p.blocks.iter().all(|b| b.text.trim().is_empty()) {
        return Err(format!("「{name}」里没有读出文字。"));
    }
    let ext = crate::paths::extension_lowercase(Path::new(&name));
    Ok(Some(Read { name, format, sha256, bytes, ext, modified, title: p.title, meta: p.meta, blocks: p.blocks, images: p.images, book: p.book }))
}

/// 文件的修改时间，存进 `kb_files.modified`、下次拿来比「改过没有」：只到秒、不带毫秒（一直这么存的，换了写法每个文件都会被当成改过、重读一遍）
pub fn iso(t: std::time::SystemTime) -> String {
    let full = crate::text::iso_of(t);
    format!("{}Z", &full[..19])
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
        Format::Table => super::tables::parse(bytes, name, stem(name)).map(plain),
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

/// Markdown 里写的图的路径 → 磁盘上的路径（相对的照原文件的文件夹）
fn image_path(dir: &Path, target: &str) -> PathBuf {
    let rel = target.trim().replace("%20", " ");
    if Path::new(&rel).is_absolute() { PathBuf::from(&rel) } else { dir.join(&rel) }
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
            let path = image_path(dir, target);
            let got = std::fs::metadata(&path).ok().filter(|m| m.is_file() && m.len() <= 20 * 1024 * 1024).and_then(|_| std::fs::read(&path).ok());
            out.push(NewImage { anchor: anchors.get(i).cloned().flatten(), seq: None, src: target.to_string(), caption: l.text.clone(), error: got.is_none().then(|| "图的文件没找到".to_string()), bytes: got });
        }
    }
    out
}

/// EPUB：先解析成书（文本层的读法，读 EPUB 交给 engine-txt），书的块从解析好的书来；插图记在它所在的那一段后面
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

/// Word：engine-word `outline` 的段落 → engine-txt 的单元（标题是大纲级别有的段落，位置是标题路径 + 这一节第几段），再用引擎切块
fn docx(bytes: &[u8], name: &str) -> Result<(String, Value, Vec<Block>), String> {
    let pkg = engine_word::package::Package::read(bytes).map_err(|e| format!("「{name}」这份 Word 读不了：{e}"))?;
    let outline = engine_word::outline::read(&pkg).map_err(|e| format!("「{name}」这份 Word 读不了：{e}"))?;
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
    /// 抄进 Studio 的那一份（相对 Studio，`Sources/Files/…`）；和文献库里的 PDF 内容一样的没有（用那个附件的原件）
    pub copy_path: Option<String>,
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
        copy_path: r.get(11)?,
    })
}

const FILE_COLUMNS: &str = "id, path, name, format, sha256, ext, bytes, modified, meta, missing_at, attachment_id, copy_path";

/// 存进来的那一份在盘上的位置：抄进 Studio 的（挪了的按内容认回来，记新位置）；和文献库里的 PDF 一样的用那个附件的原件
pub fn stored(c: &Connection, studio: &Studio, f: &FileRow) -> Result<PathBuf, String> {
    if let Some(rel) = f.copy_path.as_deref() {
        if let Some(path) = studio.abs(rel).filter(|p| p.as_os_str() == f.path.as_str()) {
            return super::layer::source_metadata(studio, rel)
                .filter(std::fs::Metadata::is_file)
                .map(|_| path)
                .ok_or_else(|| format!("「{}」的原文件不在了。", f.name));
        }
        let mut taken = std::collections::HashSet::new();
        // 别的行（内容不同的）记着的不认
        let mut st = c.prepare("SELECT DISTINCT copy_path FROM kb_files WHERE copy_path IS NOT NULL AND sha256 <> ?1").map_err(err)?;
        for r in st.query_map([&f.sha256], |r| r.get::<_, String>(0)).map_err(err)? {
            if let Some(p) = studio.abs(&r.map_err(err)?) {
                taken.insert(p);
            }
        }
        return match crate::sources::locate(studio, rel, Some(&f.sha256), Some(f.bytes as u64), &taken) {
            crate::sources::Found::Here(p) => Ok(p),
            crate::sources::Found::Moved(p, new) => {
                c.execute("UPDATE kb_files SET copy_path = ?2 WHERE copy_path = ?1", params![rel, new]).map_err(err)?;
                Ok(p)
            }
            crate::sources::Found::Missing => Err(format!("Studio 的 Sources 里找不到「{}」存进来的那一份（可能被挪出去或删了）。", f.name)),
        };
    }
    if let Some(att) = f.attachment_id {
        return crate::originals::file(c, studio, att)?.ok_or_else(|| crate::originals::MISSING.to_string());
    }
    Err(format!("「{}」存进来的那一份不在了。", f.name))
}

/// 同 `stored`，Studio 照设置取（`root` 是数据目录）
pub fn stored_in(c: &Connection, root: &Path, f: &FileRow) -> Result<PathBuf, String> {
    stored(c, &crate::studio::resolve(c, root), f)
}

/// 用 Studio 的路径认回旧副本，优先复用主记录。
pub fn at_path(c: &Connection, path: &str, rel: &str) -> Result<Option<FileRow>, String> {
    // 先认 Studio 里的位置；`path` 只认没在 Studio 里记位置的（认回来挪到别处的，旧 `path` 不算）
    c.query_row(&format!("SELECT {FILE_COLUMNS} FROM kb_files
        WHERE copy_path = ?2 OR (path = ?1 AND copy_path IS NULL)
        ORDER BY copy_path = ?2 DESC, path = ?1 DESC, json_extract(meta, '$.alias') IS NULL DESC, id LIMIT 1"),
        params![path, rel], file_row).optional().map_err(err)
}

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

/// 材料的副标题：「Markdown · 读书笔记.md」；表格只收了前面一部分的加「前 N / M 行」
fn sub_of(r: &Read) -> String {
    match super::tables::kept_note(&r.meta) {
        Some(note) => format!("{} · {} · {note}", r.format.label(), r.name),
        None => format!("{} · {}", r.format.label(), r.name),
    }
}

/// 保存已读好的文件，复用旧副本关联的材料和段落编号。交回的 `Swap`：调用方的事务提交了 `done`，没提交 `undo`
pub fn plant(c: &Connection, studio: &Studio, r: &Read, rel: &str, old: Option<&FileRow>, now: &str) -> Result<(Material, super::images::Swap), String> {
    let path = studio.abs(rel).ok_or("原件的位置不对")?;
    let path = path.to_string_lossy();
    let mut meta = r.meta.clone();
    // 本机 PDF：段落是从哪份内容切的（`cut`）；新内容切好以前留着旧的，旧段落不指向新文件（`pdf_current`）
    if r.format == Format::Pdf {
        let before = old.filter(|f| f.format == "pdf").map(|f| f.meta.get("cut").and_then(Value::as_str).unwrap_or(&f.sha256).to_string());
        meta["cut"] = json!(before.unwrap_or_default());
    }
    let source = if let Some(book) = &r.book {
        let (text, bm) = &**book;
        let uid = match old.and_then(|f| f.meta["text"].as_str()) {
            Some(uid) if c.query_row("SELECT EXISTS (SELECT 1 FROM concept_texts WHERE uid = ?1)", [uid], |r| r.get::<_, bool>(0)).map_err(err)? => {
                crate::concept::reparse::apply_in(c, uid, text, bm, &r.sha256, String::new())?;
                uid.to_string()
            }
            _ => crate::concept::commands::save_text_in(c, text, bm, None, None, &r.sha256, None)?,
        };
        meta["text"] = json!(uid);
        Some(uid)
    } else {
        None
    };
    let file: i64 = c.query_row(
        "INSERT INTO kb_files (id, path, name, format, sha256, ext, bytes, modified, meta, added_at, updated_at, copy_path)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, ?11)
         ON CONFLICT(id) DO UPDATE SET path = excluded.path, name = excluded.name, format = excluded.format,
           sha256 = excluded.sha256, ext = excluded.ext, bytes = excluded.bytes, modified = excluded.modified,
           meta = excluded.meta, updated_at = excluded.updated_at, copy_path = excluded.copy_path,
           missing_at = NULL, attachment_id = NULL
         RETURNING id",
        params![old.map(|f| f.id), path, r.name, r.format.key(), r.sha256, r.ext, r.bytes.len() as i64, r.modified, meta.to_string(), now, rel],
        |r| r.get(0),
    ).map_err(err)?;
    let (kind, source_kind, source_ref) = match source {
        Some(uid) => ("full", "concept_text", uid),
        None => (r.format.kind(), SOURCE, file.to_string()),
    };
    let sub = sub_of(r);
    let m = store::material_add(c, &Material {
        kind: kind.into(), title: r.title.clone(), sub: sub.clone(),
        source_kind: Some(source_kind.into()), source_ref: Some(source_ref), ..Default::default()
    }, now)?;
    c.execute("UPDATE kb_materials SET title = ?2, sub = ?3, kind = ?4, tended_at = ?5 WHERE id = ?1", params![m.id, r.title, sub, kind, now]).map_err(err)?;
    if r.format == Format::Pdf {
        pdf_blocks_now(c, m.id, &r.sha256)?;
    } else if r.book.is_none() {
        super::passages::write(c, m.id, &r.blocks)?;
    }
    let swap = super::images::replace(c, studio, m.id, &r.images, &crate::sources::assets_dir(rel))?;
    match store::material_get(c, &m.uid) {
        Ok(m) => Ok((m, swap)),
        Err(e) => {
            swap.undo(studio);
            Err(e)
        }
    }
}

/// 本机 PDF：后台已经读完这份内容（别处种过、文献库里有同样的）就现在切块，记下段落切自这份内容（`meta.cut`）；
/// 不然等后台读完（`kb::pdf::on_pdf_ready`）
pub(super) fn pdf_blocks_now(c: &Connection, material: i64, sha: &str) -> Result<(), String> {
    if let Some(blocks) = super::pdf::blocks_of(c, sha, None)? {
        // 旧段落也是从这份内容切的：一块都不删
        let same = c
            .query_row(
                "SELECT IFNULL(json_extract(k.meta, '$.cut'), ?2) = ?2 FROM kb_files k JOIN kb_materials m ON m.source_kind = ?3 AND m.source_ref = CAST(k.id AS TEXT) WHERE m.id = ?1",
                params![material, sha, SOURCE],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?
            .unwrap_or(false);
        super::passages::write_pdf(c, material, &blocks, same)?;
        super::pdf::settle_kind(c, material, sha)?;
        c.execute(
            "UPDATE kb_files SET meta = json_set(meta, '$.cut', ?2)
              WHERE sha256 = ?2 AND CAST(id AS TEXT) = (SELECT source_ref FROM kb_materials WHERE id = ?1 AND source_kind = ?3)",
            params![material, sha, SOURCE],
        )
        .map_err(err)?;
    }
    Ok(())
}

/// 本机 PDF 的段落切自现在这份内容（换了内容、新的还没切好时是 false：旧段落不指向新文件）。别的格式都是 true
pub fn pdf_current(f: &FileRow) -> bool {
    f.format != "pdf" || f.meta.get("cut").and_then(Value::as_str).is_none_or(|cut| cut == f.sha256)
}

/// 「打开原文件」：原来的路径还在就开它，不在了开存进来的那一份（Studio 的 `Sources/Files/` 里，只读）
pub fn open_target(c: &Connection, root: &Path, material_uid: &str) -> Result<PathBuf, String> {
    let f = of_material(c, material_uid)?.ok_or("这份材料不是本机文件。")?;
    let original = PathBuf::from(&f.path);
    if original.is_file() {
        return Ok(original);
    }
    stored_in(c, root, &f)
}

// ---------- 给模型的「文件」一组工具（engine-txt 的 txt_*） ----------

/// 文件标识：`FILE-3`
pub fn file_id(id: i64) -> String {
    format!("FILE-{id}")
}

/// 一份材料给模型看的文件编号（引擎工具读得了的本机文件：文字、EPUB、Word；PDF 的编号另外给）：「FILE-3」
pub fn tool_id(c: &Connection, source_kind: Option<&str>, source_ref: Option<&str>) -> Result<Option<String>, String> {
    Ok(of_source(c, source_kind, source_ref)?.filter(|f| Format::from_key(&f.format).is_some_and(|f| f.engine() && f != Format::Pdf)).map(|f| file_id(f.id)))
}

/// 存进来的那一份的路径（只放行引擎工具读得了的格式，`Format::engine`）。文件名用原来的（引擎按扩展名认格式）
pub fn tool_file(c: &Connection, root: &Path, id: i64) -> Result<PathBuf, String> {
    let f = file(c, id)?.ok_or_else(|| format!("原文里没有 {}。", file_id(id)))?;
    let format = Format::from_key(&f.format).ok_or_else(|| format!("{} 的格式不认得。", file_id(id)))?;
    if !format.engine() {
        return Err(format!("{} 是{}，引擎工具读不了；用 pith_read_source 读它的段落。", file_id(id), format.label()));
    }
    if material_of(c, &f)?.is_none() {
        return Err(format!("{} 已经不在原文里了。", file_id(id)));
    }
    stored_in(c, root, &f)
}
