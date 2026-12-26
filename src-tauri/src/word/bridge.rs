//! Word 宏的协议（经本机服务 `POST /v1/word`）。宏把 Word 里的情况（引文控件的 tag、数据部件）发来，
//! Pith 算好每处引文与书目应有的内容，宏照着写回 Word。业务规则（刷新计划、Zotero 对应）在 Rust，排版在 WebView。
//!
//! 请求：一段 JSON，`cmd` 为 ping / pick / refresh / styles / zotero / formats / format / open / show / check / final。
//! 回复：按行的制表符分隔文本（VBA 好解析）。第一行 `OK` 或 `ERR\t<原因>`。Word 里的文字一律英文。
//!   P\t<文献 JSON>                      pick：选好的文献（[{id, locator?, label?, …}]）
//!   X                                   pick：取消了
//!   D                                   pick：要删除正在编辑的这处引文
//!   C\t<序号>\t<新tag或空>\t<文字>\t<格式>  refresh：每处引文
//!   B\t<悬挂缩进pt>\t<条数>              书目格式
//!   E\t<文字>\t<格式>                    每条书目
//!   Y\t<样式 ID>\t<名字>\t<1 当前 / 0>    styles：Word 里「Style」菜单的每一项
//!   F\t<名字>                            formats：Word 里「Format」菜单的每一项（排版规范）
//!   Z\t<第几个 Zotero 域>\t<新引文 ID>    zotero：这个域换成哪处 Pith 引文（没列出的不换）
//!   M\t<总结>                            zotero：结果（一段话）
//!   M\t<总结>\t<quiet或review>          format：只有 review 要弹小结
//!   O\t<编号>                            format：副本的一次性编号，`open` 带上它（`id`）才打开那一份
//!   N\t<提示>                            要告诉用户的事（跳过的引文等）
//!   S\t<数据部件 XML>                    新的数据部件（不带 XML 声明）
//!   K\t<跳到哪>\t<文字>                  check：列表里的一行。跳到第几处引文（从 0 起）、B 书目、空的不能点；没有问题也有一行
//!   F\t<文件名>\t<编号>                  final：交稿副本；宏显示完再用 `open` 带上编号（`id`）请 Pith 打开，编号只用一次
//! 文字转义：\\ \t \n \r。格式：「长度:标记」逗号分隔，长度按 UTF-16 计（与 VBA 一致），标记 i 斜体 b 粗体 p 上标 d 下标 c 小型大写 u 下划线。

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use pith_word::cite::flatten::{self, FlattenError};
use pith_word::cite::lint::{self, At};
use pith_word::cite::plan::{DocCitation, Issue, Render, plan_refresh, referenced_items};
use pith_word::cite::store::{self, DocStore};
use pith_word::cite::zotero::{self, ItemKey};
use pith_word::cite::{CitationData, CiteItemRef, Run};
use serde::Deserialize;
use serde_json::Value;

use super::format::Unusable;
use super::styles::{self, Style};

/// 置顶搜索窗要的东西
#[derive(Clone, Debug, Default)]
pub struct PickRequest {
    /// 编辑已有引文：它现在的文献（新插入时为 None）
    pub editing: Option<Vec<CiteItemRef>>,
    /// 文档里的文献快照（文献库里没有的文献，显示标题用）
    pub snapshots: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PickOutcome {
    Cancel,
    Items(Vec<CiteItemRef>),
    /// 删除正在编辑的引文
    Remove,
}

pub trait Host {
    fn version(&self) -> String;
    fn library(&self, uids: &BTreeSet<String>) -> Result<BTreeMap<String, Value>, String>;
    fn renderer(&self) -> &dyn Render;
    /// 打开置顶搜索窗，等用户选完（或取消）
    fn pick(&self, req: PickRequest) -> Result<PickOutcome, String>;
    /// 全部样式（内置 + 导入）
    fn styles(&self) -> Vec<Style>;
    /// Zotero 条目 → 文献库 uid
    fn resolve_zotero(&self, key: &ItemKey) -> Option<String>;
    /// 能用的排版规范名
    fn formats(&self) -> Result<Vec<String>, String>;
    /// 照规范排出 `path` 的副本，交回（英文小结、副本的一次性编号、是否要人核对）
    fn format(&self, spec: &str, path: &str) -> Result<(String, String, bool), String>;
    /// Word 报的 `FullName` 是本机哪个文件；不能碰的地方不给
    fn document(&self, full_name: &str) -> Result<PathBuf, Unusable>;
    /// 记下一份写好的副本，交回一次性编号
    fn hold(&self, copy: PathBuf) -> Result<String, String>;
    /// 在 Word 里打开这个编号的副本（Pith 递给它，Word 的沙盒才读得到）；不等它打开
    fn open_formatted(&self, id: &str) -> Result<(), String>;
    fn show(&self);
    fn now(&self) -> String;
    fn new_id(&self) -> String;
    /// 这些文献里在回收站的
    fn trashed(&self, uids: &BTreeSet<String>) -> Result<BTreeSet<String>, String>;
}

#[derive(Deserialize)]
struct Add {
    #[serde(rename = "citationID")]
    citation_id: String,
    items: Vec<CiteItemRef>,
}

#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "lowercase")]
enum Payload {
    Ping,
    Show,
    Pick {
        /// 正在编辑的引文 ID；空：新插入
        #[serde(default)]
        edit: String,
        #[serde(default)]
        store: String,
    },
    Refresh {
        #[serde(default)]
        style: String,
        #[serde(default)]
        store: String,
        #[serde(default)]
        tags: Vec<String>,
        #[serde(default)]
        add: Option<Add>,
    },
    Styles {
        #[serde(default)]
        store: String,
    },
    Formats,
    Format { spec: String, path: String },
    Open { id: String },
    Zotero {
        #[serde(default)]
        codes: Vec<String>,
        /// 拼好的 ZOTERO_PREF_1、_2… 文本
        #[serde(default)]
        prefs: String,
        #[serde(default)]
        store: String,
    },
    Check {
        #[serde(default)]
        store: String,
        #[serde(default)]
        tags: Vec<String>,
        /// 每处引文现在的文字；null：有修订痕迹，读不准
        #[serde(default)]
        texts: Vec<Option<String>>,
        /// 每个书目控件现在的文字
        #[serde(default)]
        bibs: Vec<Option<String>>,
    },
    Final {
        /// 存盘的原稿
        #[serde(default)]
        path: String,
    },
}

pub fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r")
}

/// 片段格式：「长度:标记」，长度按 UTF-16
pub fn fmt(runs: &[Run]) -> String {
    runs.iter()
        .map(|r| {
            let mut f = String::new();
            for (on, c) in [(r.italic, 'i'), (r.bold, 'b'), (r.sup, 'p'), (r.sub, 'd'), (r.small_caps, 'c'), (r.underline, 'u')] {
                if on {
                    f.push(c);
                }
            }
            format!("{}:{f}", r.text.encode_utf16().count())
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn err(msg: &str) -> String {
    format!("ERR\t{}", esc(msg))
}

const LIBRARY_ERROR: &str = "Pith could not read its library.";

fn no_style(id: &str) -> String {
    format!("This document uses a citation style Pith does not have ({id}). Import the .csl file in Pith settings, or choose another style.")
}

pub fn handle(host: &dyn Host, body: &[u8]) -> String {
    let payload: Payload = match serde_json::from_slice(body) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Word 请求解析失败：{e}");
            return err("Pith did not understand the request from Word. Please reinstall the Word integration in Pith settings.");
        }
    };
    let r = match payload {
        Payload::Ping => Ok(format!("OK\tPith {}", host.version())),
        Payload::Show => {
            host.show();
            Ok("OK".into())
        }
        Payload::Pick { edit, store } => pick(host, &edit, &store),
        Payload::Refresh { style, store, tags, add } => refresh(host, &style, &store, tags, add),
        Payload::Styles { store } => style_menu(host, &store),
        Payload::Formats => host.formats().map(|all| std::iter::once("OK".to_string()).chain(all.iter().map(|n| format!("F\t{}", esc(n)))).collect::<Vec<_>>().join("\n")).map_err(|e| {
            eprintln!("列不出排版规范：{e}");
            "Pith could not read its formats.".to_string()
        }),
        Payload::Format { spec, path } => host.format(&spec, &path).map(|(text, id, review)| {
            let mode = if review { "review" } else { "quiet" };
            format!("OK\nM\t{}\t{mode}\nO\t{}", esc(&text), esc(&id))
        }),
        Payload::Open { id } => host.open_formatted(&id).map(|()| "OK".into()),
        Payload::Zotero { codes, prefs, store } => from_zotero(host, &codes, &prefs, &store),
        Payload::Check { store, tags, texts, bibs } => review(host, &store, tags, &texts, &bibs),
        Payload::Final { path } => final_copy(host, &path),
    };
    r.unwrap_or_else(|e| err(&e))
}

/// 文档里的数据部件：空 → None；读不了 → 英文原因
fn parse_store(xml: &str) -> Result<Option<DocStore>, String> {
    if xml.trim().is_empty() { Ok(None) } else { store::parse(xml).map(Some).map_err(|e| e.en()) }
}

fn pick(host: &dyn Host, edit: &str, store_xml: &str) -> Result<String, String> {
    let doc = parse_store(store_xml)?;
    let editing = (!edit.is_empty()).then(|| doc.as_ref().and_then(|s| s.citations.get(edit)).map(|c| c.items.clone()).unwrap_or_default());
    let req = PickRequest { editing, snapshots: doc.map(|s| s.items).unwrap_or_default() };
    let out = host.pick(req).map_err(|e| {
        eprintln!("搜索窗出错：{e}");
        "Pith could not open its citation window. Make sure Pith has finished starting, then try again.".to_string()
    })?;
    Ok(match out {
        PickOutcome::Cancel => "OK\nX".into(),
        PickOutcome::Remove => "OK\nD".into(),
        PickOutcome::Items(items) if items.is_empty() => "OK\nX".into(),
        PickOutcome::Items(items) => format!("OK\nP\t{}", esc(&serde_json::to_string(&items).map_err(|e| e.to_string())?)),
    })
}

/// 菜单里的字：空白归一，去掉 XML 不允许的字符
fn label(s: &str) -> String {
    pith_word::xml::clean(s).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn style_menu(host: &dyn Host, store_xml: &str) -> Result<String, String> {
    let current = parse_store(store_xml)?.map(|s| s.style).unwrap_or_else(|| styles::DEFAULT.to_string());
    let mut out = vec!["OK".to_string()];
    for s in host.styles() {
        out.push(format!("Y\t{}\t{}\t{}", esc(&s.id), esc(&label(&s.en)), u8::from(s.id == current)));
    }
    Ok(out.join("\n"))
}

fn refresh(host: &dyn Host, style: &str, store_xml: &str, tags: Vec<String>, add: Option<Add>) -> Result<String, String> {
    let now = host.now();
    // 没用过 Pith 的文档点 Refresh：不往里写数据部件，文档不算改过
    let untouched = store_xml.trim().is_empty() && style.is_empty() && tags.is_empty() && add.is_none();
    let mut doc_store = parse_store(store_xml)?.unwrap_or_else(|| DocStore::new(styles::DEFAULT, &now));
    let known = |id: &str| host.styles().iter().any(|s| s.id == id);
    if !style.is_empty() {
        if !known(style) {
            return Err(format!("Unknown citation style: {style}"));
        }
        doc_store.style = style.to_string();
    }
    if !known(&doc_store.style) {
        return Err(no_style(&doc_store.style));
    }
    if let Some(a) = add {
        // 编辑：保留原来的创建时间
        let created = doc_store.citations.get(&a.citation_id).map(|c| c.created.clone()).filter(|c| !c.is_empty()).unwrap_or_else(|| now.clone());
        doc_store.citations.insert(a.citation_id, CitationData::new(a.items, &created));
    }
    let doc: Vec<DocCitation> = tags.into_iter().map(|tag| DocCitation { tag, signature: None }).collect();
    let lib = host.library(&referenced_items(&doc, &doc_store)).map_err(|e| {
        eprintln!("读文献库失败：{e}");
        LIBRARY_ERROR.to_string()
    })?;
    let plan = plan_refresh(&doc, &doc_store, &lib, host.renderer(), &mut || host.new_id(), &now).map_err(|e| {
        eprintln!("引文排版失败：{e}");
        "Pith could not format the citations. Make sure the Pith window has finished loading, then try again.".to_string()
    })?;
    let mut out = vec!["OK".to_string()];
    for c in &plan.citations {
        out.push(format!("C\t{}\t{}\t{}\t{}", c.index, c.retag.as_deref().unwrap_or(""), esc(&c.text), fmt(&c.runs)));
    }
    let paragraphs = plan.bibliography.paragraphs();
    out.push(format!("B\t{}\t{}", plan.bibliography.hanging_indent_pt, paragraphs.len()));
    for p in &paragraphs {
        out.push(format!("E\t{}\t{}", esc(&pith_word::cite::runs_text(p)), fmt(p)));
    }
    // 复制粘贴来的引文换了新 ID，是照常的事，不弹
    for i in plan.issues.iter().filter(|i| !matches!(i, Issue::Duplicate { .. })) {
        out.push(format!("N\t{}", esc(&i.en())));
    }
    if !untouched {
        out.push(format!("S\t{}", esc(&store::serialize_bare(&plan.store))));
    }
    Ok(out.join("\n"))
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// Word 里的 Zotero 引文换成 Pith 引文：给每个能换的域一个新引文 ID，数据写进数据部件；宏负责换控件、再刷新一次
fn from_zotero(host: &dyn Host, codes: &[String], prefs: &str, store_xml: &str) -> Result<String, String> {
    let now = host.now();
    let existing = parse_store(store_xml)?;
    let had_store = existing.is_some();
    let all = host.styles();
    let zotero_style = zotero::parse_prefs(prefs).and_then(|p| p.style);
    let mapped = zotero_style.as_deref().and_then(|u| all.iter().find(|s| s.uri == u)).map(|s| s.id.clone());
    let mut doc_store = existing.unwrap_or_else(|| DocStore::new(mapped.as_deref().unwrap_or(styles::DEFAULT), &now));
    let m = zotero::convert(codes, &|k| host.resolve_zotero(k), &now);
    let mut out = vec!["OK".to_string()];
    for (i, c) in m.citations.iter().enumerate() {
        if let Some(c) = c {
            let id = host.new_id();
            doc_store.citations.insert(id.clone(), c.data.clone());
            out.push(format!("Z\t{i}\t{}", esc(&id)));
        }
    }
    for (id, snap) in m.snapshots {
        doc_store.items.entry(id).or_insert(snap);
    }
    let st = &m.stats;
    let mut lines = vec![format!("Converted {} of {} Zotero citation(s).", st.converted, st.citations)];
    lines.push(format!("{} matched your Pith library.", plural(st.in_library, "reference")));
    if st.from_document > 0 {
        lines.push(format!("{} not in your Pith library; Pith uses the copy stored in this document.", if st.from_document == 1 { "1 reference is".to_string() } else { format!("{} references are", st.from_document) }));
    }
    if st.missing > 0 {
        lines.push(format!("{} had no data anywhere and dropped.", plural(st.missing, "reference")));
    }
    if st.edited > 0 {
        lines.push(format!("{} had been edited by hand in Zotero; Pith formats them from the style again.", plural(st.edited, "citation")));
    }
    let left = st.citations - st.converted;
    if left > 0 {
        lines.push(format!("{} could not be converted and stayed as Zotero citations.", plural(left, "citation")));
    }
    let style_name = |id: &str| all.iter().find(|s| s.id == id).map(|s| s.en.clone()).unwrap_or_else(|| id.to_string());
    match (had_store, &zotero_style, &mapped) {
        (true, _, _) => lines.push(format!("Style: {} (this document already had Pith citations).", style_name(&doc_store.style))),
        (false, Some(z), None) => lines.push(format!("Zotero used a style Pith does not have ({z}). Pith uses {} for now; import that .csl file in Pith to switch.", style_name(&doc_store.style))),
        _ => lines.push(format!("Style: {}.", style_name(&doc_store.style))),
    }
    out.push(format!("M\t{}", esc(&lines.join("\n"))));
    out.push(format!("S\t{}", esc(&store::serialize_bare(&doc_store))));
    Ok(out.join("\n"))
}

/// 列表最多几行；再多的话先改这些
const CHECK_ROWS: usize = 30;

/// 引文检查：不改文档，照现在的数据排一遍，和文档里的比；规则在 `lint`
fn review(host: &dyn Host, store_xml: &str, tags: Vec<String>, texts: &[Option<String>], bibs: &[Option<String>]) -> Result<String, String> {
    let row = |at: &str, text: &str| format!("K\t{at}\t{}", esc(&label(text)));
    if tags.is_empty() {
        return Ok(format!("OK\n{}", row("", "No Pith citations")));
    }
    let now = host.now();
    let doc_store = parse_store(store_xml)?.unwrap_or_else(|| DocStore::new(styles::DEFAULT, &now));
    if !host.styles().iter().any(|s| s.id == doc_store.style) {
        return Err(no_style(&doc_store.style));
    }
    let doc: Vec<DocCitation> = tags.into_iter().map(|tag| DocCitation { tag, signature: None }).collect();
    let uids = referenced_items(&doc, &doc_store);
    let read = |e: String| {
        eprintln!("读文献库失败：{e}");
        LIBRARY_ERROR.to_string()
    };
    let lib = host.library(&uids).map_err(read)?;
    let trashed = host.trashed(&uids).map_err(read)?;
    let plan = plan_refresh(&doc, &doc_store, &lib, host.renderer(), &mut || host.new_id(), &now).map_err(|e| {
        eprintln!("引文排版失败：{e}");
        "Pith could not format the citations. Make sure the Pith window has finished loading, then try again.".to_string()
    })?;
    let known: BTreeSet<String> = lib.into_keys().collect();
    let found = lint::review(&plan, &lint::Shown { citations: texts, bibliographies: bibs }, &lint::Shelf { known: &known, trashed: &trashed });
    let mut out = vec!["OK".to_string()];
    let skipped = texts.iter().chain(bibs).filter(|text| text.is_none()).count();
    if skipped > 0 {
        out.push(row("", &format!("Tracked changes: {skipped} unchecked")));
    }
    for p in found.iter().take(CHECK_ROWS) {
        let at = match p.at {
            At::Citation(i) => i.to_string(),
            At::Bibliography => "B".into(),
            At::Nowhere => String::new(),
        };
        out.push(row(&at, &p.text));
    }
    match found.len() {
        0 if skipped == 0 => out.push(row("", "No problems")),
        n if n > CHECK_ROWS => out.push(row("", &format!("{} more", n - CHECK_ROWS))),
        _ => {}
    }
    Ok(out.join("\n"))
}

/// 原稿旁边的副本名：「Thesis (Final).docx」，有了就「Thesis (Final 2).docx」
fn final_name(src: &Path, n: u32) -> PathBuf {
    let stem = src.file_stem().unwrap_or_default().to_string_lossy();
    let ext = src.extension().map_or("docx".into(), |e| e.to_string_lossy());
    let tail = if n < 2 { "Final".to_string() } else { format!("Final {n}") };
    src.with_file_name(format!("{stem} ({tail}).{ext}"))
}

/// 写一个新文件，绝不覆盖；写到一半出错就把这半截删掉
fn write_beside(src: &Path, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let mut n = 1;
    loop {
        let out = final_name(src, n);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&out) {
            Ok(mut f) => {
                return match f.write_all(bytes).and_then(|_| f.sync_all()) {
                    Ok(()) => Ok(out),
                    Err(e) => {
                        let _ = std::fs::remove_file(&out);
                        Err(e)
                    }
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    }
}

/// 交稿副本：读盘上的原稿，拆掉 Pith 的控件和数据，写成旁边的新文件；宏收到回话再请 Pith 打开。原稿只读。
fn final_copy(host: &dyn Host, path: &str) -> Result<String, String> {
    let files = |e: std::io::Error, what: &str| {
        eprintln!("交稿副本：{what} 出错：{e}");
        match e.kind() {
            std::io::ErrorKind::PermissionDenied => format!("macOS did not let Pith {what} this folder. Allow Pith in System Settings > Privacy & Security > Files and Folders, or save the document in another folder."),
            std::io::ErrorKind::NotFound => "Pith could not find this document on disk. Save it, then try again.".to_string(),
            _ => format!("Pith could not {what} this folder."),
        }
    };
    let src = host.document(path).map_err(|e| match e {
        Unusable::NotOnDisk if path.contains("://") => "Final Copy needs a file on this Mac. Save a copy of this document on this Mac first.".to_string(),
        Unusable::NotOnDisk => "Save this document first.".into(),
        Unusable::OffLimits => "This document is kept in a folder Pith does not write to. Save a copy somewhere else, then make the final copy there.".into(),
        Unusable::Io(e) => files(e, "read"),
    })?;
    if !src.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("docx")) {
        return Err("Final Copy needs a .docx file. Save as .docx first.".into());
    }
    let bytes = std::fs::read(&src).map_err(|e| files(e, "read"))?;
    let copy = flatten::flatten(&bytes).map_err(|e| {
        if !matches!(e, FlattenError::NoPith) {
            eprintln!("交稿副本：{}", e.zh());
        }
        e.en()
    })?;
    let out = write_beside(&src, &copy).map_err(|e| files(e, "write to"))?;
    let name = esc(&out.file_name().unwrap_or_default().to_string_lossy());
    Ok(format!("OK\nF\t{name}\t{}", esc(&host.hold(out)?)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pith_word::cite::fixture::{self, NumberedRender};
    use std::cell::Cell;

    struct Fake {
        n: Cell<u32>,
        /// 搜索窗的结果
        outcome: PickOutcome,
        /// 搜索窗收到的请求
        asked: std::cell::RefCell<Option<PickRequest>>,
        shown: Cell<bool>,
        trashed: BTreeSet<String>,
        /// 在 Word 里打开过的文件
        opened: std::cell::RefCell<Vec<PathBuf>>,
        /// 写好还没打开的副本
        held: std::cell::RefCell<BTreeMap<String, PathBuf>>,
        home: PathBuf,
    }

    impl Host for Fake {
        fn version(&self) -> String {
            "0.2.0".into()
        }
        fn library(&self, uids: &BTreeSet<String>) -> Result<BTreeMap<String, Value>, String> {
            fixture::lookup(uids)
        }
        fn renderer(&self) -> &dyn Render {
            &NumberedRender
        }
        fn pick(&self, req: PickRequest) -> Result<PickOutcome, String> {
            *self.asked.borrow_mut() = Some(req);
            Ok(self.outcome.clone())
        }
        fn styles(&self) -> Vec<Style> {
            let mut all = styles::builtin().to_vec();
            all.push(Style { id: "http://x/imported".into(), label: "导入的样式".into(), en: "Imported & co".into(), file: "x.csl".into(), uri: "http://x/imported".into(), kind: "author-date".into(), locator: None, imported: true, parent: None });
            all
        }
        fn resolve_zotero(&self, k: &ItemKey) -> Option<String> {
            fixture::zotero_resolve(k)
        }
        fn formats(&self) -> Result<Vec<String>, String> {
            Ok(vec!["学校规范".into(), "A\tB".into()])
        }
        fn format(&self, spec: &str, path: &str) -> Result<(String, String, bool), String> {
            if spec == "学校规范" { Ok((format!("Formatted 3 paragraphs.\n{path}"), self.hold(path.into())?, path == "/x/b.docx")) } else { Err("This format is no longer in Pith.".into()) }
        }
        fn document(&self, full_name: &str) -> Result<PathBuf, Unusable> {
            crate::word::format::document(&self.home.join("Studio"), &self.home.join("data"), &self.home, full_name)
        }
        fn hold(&self, copy: PathBuf) -> Result<String, String> {
            let id = self.new_id();
            self.held.borrow_mut().insert(id.clone(), copy);
            Ok(id)
        }
        fn open_formatted(&self, id: &str) -> Result<(), String> {
            let copy = self.held.borrow_mut().remove(id).ok_or("no such copy")?;
            self.opened.borrow_mut().push(copy);
            Ok(())
        }
        fn show(&self) {
            self.shown.set(true);
        }
        fn now(&self) -> String {
            fixture::NOW.into()
        }
        fn new_id(&self) -> String {
            self.n.set(self.n.get() + 1);
            format!("n{}", self.n.get())
        }
        fn trashed(&self, uids: &BTreeSet<String>) -> Result<BTreeSet<String>, String> {
            Ok(self.trashed.intersection(uids).cloned().collect())
        }
    }

    fn host() -> Fake {
        Fake { n: Cell::new(0), outcome: PickOutcome::Items(vec![CiteItemRef::new("rl-item-0003").with_locator("17")]), asked: Default::default(), shown: Cell::new(false), trashed: BTreeSet::new(), opened: Default::default(), held: Default::default(), home: "/nowhere".into() }
    }

    fn lines(s: &str) -> Vec<Vec<String>> {
        s.split('\n').map(|l| l.split('\t').map(str::to_string).collect()).collect()
    }

    #[test]
    fn ping_show_and_errors() {
        let h = host();
        assert_eq!(handle(&h, br#"{"cmd":"ping"}"#), "OK\tPith 0.2.0");
        assert_eq!(handle(&h, br#"{"cmd":"show"}"#), "OK");
        assert!(h.shown.get());
        assert!(handle(&h, b"not json").starts_with("ERR\t"));
        assert!(handle(&h, br#"{"cmd":"format-my-disk"}"#).starts_with("ERR\t"));
    }

    /// 新插入：搜索窗没有预填；选好的文献（带页码）原样交给宏
    #[test]
    fn pick_new_citation() {
        let h = host();
        assert_eq!(handle(&h, br#"{"cmd":"pick","edit":"","store":""}"#), "OK\nP\t[{\"id\":\"rl-item-0003\",\"locator\":\"17\"}]");
        assert!(h.asked.borrow().as_ref().unwrap().editing.is_none());
        let cancel = Fake { outcome: PickOutcome::Cancel, ..host() };
        assert_eq!(handle(&cancel, br#"{"cmd":"pick"}"#), "OK\nX");
        let none = Fake { outcome: PickOutcome::Items(vec![]), ..host() };
        assert_eq!(handle(&none, br#"{"cmd":"pick"}"#), "OK\nX", "什么都没选等于取消");
    }

    /// 编辑：搜索窗预填这处引文现在的文献与文档快照；可以删除
    #[test]
    fn pick_edits_or_removes_an_existing_citation() {
        let mut s = DocStore::new("apa", fixture::NOW);
        s.citations.insert("c1".into(), CitationData::new(vec![CiteItemRef::new("rl-item-0001").with_locator("5")], fixture::NOW));
        s.items.insert("zotero-u-X".into(), serde_json::json!({ "id": "zotero-u-X", "title": "Only in doc" }));
        let body = serde_json::json!({ "cmd": "pick", "edit": "c1", "store": store::serialize_bare(&s) }).to_string();
        let h = host();
        assert!(handle(&h, body.as_bytes()).starts_with("OK\nP\t"));
        let asked = h.asked.borrow().clone().unwrap();
        assert_eq!(asked.editing.unwrap(), vec![CiteItemRef::new("rl-item-0001").with_locator("5")]);
        assert!(asked.snapshots.contains_key("zotero-u-X"));
        // 文档里没有这处引文的数据（从别的文档粘贴来的）：照样打开，空的，重新选
        let body2 = serde_json::json!({ "cmd": "pick", "edit": "pasted", "store": store::serialize_bare(&s) }).to_string();
        handle(&h, body2.as_bytes());
        assert_eq!(h.asked.borrow().clone().unwrap().editing, Some(vec![]));
        let rm = Fake { outcome: PickOutcome::Remove, ..host() };
        assert_eq!(handle(&rm, body.as_bytes()), "OK\nD");
    }

    /// 编辑已有引文：同一个 ID 换成新的文献，保留创建时间
    #[test]
    fn refresh_with_an_edited_citation_keeps_its_id() {
        let h = host();
        let mut s = DocStore::new("gbt7714-2015-numeric", "2026-01-01T00:00:00Z");
        s.citations.insert("c1".into(), CitationData::new(vec![CiteItemRef::new("rl-item-0001")], "2026-01-01T00:00:00Z"));
        let body = serde_json::json!({ "cmd": "refresh", "store": store::serialize_bare(&s), "tags": ["pith:cite:c1"], "add": { "citationID": "c1", "items": [{ "id": "rl-item-0002", "locator": "9" }] } });
        let l = lines(&handle(&h, body.to_string().as_bytes()));
        assert_eq!(l[1], ["C", "0", "", "[1:9]", "5:p"]);
        let st = store::parse(&l.last().unwrap()[1].replace("\\\\", "\\")).unwrap();
        assert_eq!(st.citations["c1"].items[0].id, "rl-item-0002");
        assert_eq!(st.citations["c1"].created, "2026-01-01T00:00:00Z");
    }

    /// 复制出来的引文还没 Refresh 就被编辑：宏先给被编辑的那个换新 ID 再发来，原件的数据不动
    #[test]
    fn editing_a_copied_citation_leaves_the_original_alone() {
        let h = host();
        let mut s = DocStore::new("gbt7714-2015-numeric", "2026-01-01T00:00:00Z");
        s.citations.insert("c1".into(), CitationData::new(vec![CiteItemRef::new("rl-item-0001")], "2026-01-01T00:00:00Z"));
        let body = serde_json::json!({ "cmd": "refresh", "store": store::serialize_bare(&s), "tags": ["pith:cite:c1", "pith:cite:c2"], "add": { "citationID": "c2", "items": [{ "id": "rl-item-0002" }] } });
        let l = lines(&handle(&h, body.to_string().as_bytes()));
        assert_eq!(l[1][..4], ["C", "0", "", "[1]"]);
        assert_eq!(l[2][..4], ["C", "1", "", "[2]"]);
        let st = store::parse(&l.last().unwrap()[1].replace("\\\\", "\\")).unwrap();
        assert_eq!(st.citations["c1"].items[0].id, "rl-item-0001");
        assert_eq!(st.citations["c2"].items[0].id, "rl-item-0002");
    }

    /// Word 的 Style 菜单：内置 + 导入的，标出当前样式
    #[test]
    fn style_menu_lists_all_and_marks_the_current_one() {
        let h = host();
        let l = lines(&handle(&h, br#"{"cmd":"styles","store":""}"#));
        assert_eq!(l[0], ["OK"]);
        assert_eq!(l[1], ["Y", "gbt7714-2015-numeric", "GB/T 7714-2015 (numeric)", "1"], "新文档默认 GB/T");
        assert_eq!(l.len(), 1 + styles::builtin().len() + 1);
        assert_eq!(l.last().unwrap(), &["Y", "http://x/imported", "Imported & co", "0"]);
        let s = store::serialize_bare(&DocStore::new("apa", fixture::NOW));
        let l = lines(&handle(&h, serde_json::json!({ "cmd": "styles", "store": s }).to_string().as_bytes()));
        assert_eq!(l.iter().filter(|x| x.get(3).map(String::as_str) == Some("1")).map(|x| x[1].as_str()).collect::<Vec<_>>(), ["apa"]);
    }

    /// Word 的 Format 菜单：列规范、照点的排、再打开副本
    #[test]
    fn format_menu_and_formatting() {
        let h = host();
        assert_eq!(handle(&h, br#"{"cmd":"formats"}"#), "OK\nF\t学校规范\nF\tA\\tB");
        let call = |spec: &str, path: &str| handle(&h, serde_json::json!({ "cmd": "format", "spec": spec, "path": path }).to_string().as_bytes());
        assert_eq!(call("学校规范", "/x/a.docx"), "OK\nM\tFormatted 3 paragraphs.\\n/x/a.docx\tquiet\nO\tn1");
        assert_eq!(call("没有", "/x/b.docx"), "ERR\tThis format is no longer in Pith.");
        assert_eq!(call("学校规范", "/x/b.docx"), "OK\nM\tFormatted 3 paragraphs.\\n/x/b.docx\treview\nO\tn2");
        // 先排的那份回话晚到，开的也是它自己的副本
        assert_eq!(handle(&h, r#"{"cmd":"open","id":"n1"}"#.as_bytes()), "OK");
        assert_eq!(handle(&h, r#"{"cmd":"open","id":"n2"}"#.as_bytes()), "OK");
        assert_eq!(*h.opened.borrow(), [PathBuf::from("/x/a.docx"), PathBuf::from("/x/b.docx")]);
        assert!(handle(&h, br#"{"cmd":"open","id":"x"}"#).starts_with("ERR\t"));
    }

    /// Word 里转换 Zotero 引文：每个能换的域一个新 ID；样式按 Zotero 的对应；库里没有的用文档自带数据
    #[test]
    fn zotero_conversion_in_word() {
        let h = host();
        let codes: Vec<String> = [("zA", vec![("rl-item-0001", None)]), ("zB", vec![("rl-item-0006", Some("4"))])]
            .iter()
            .map(|(id, items)| {
                let x = fixture::zotero_citation(id, items, "[1]");
                // 取出域代码（instrText 拼起来）
                let xml = format!("<r xmlns:w=\"{}\">{x}</r>", engine_word::NS_W);
                let doc = roxmltree::Document::parse(&xml).unwrap();
                doc.descendants().filter(|n| n.has_tag_name((engine_word::NS_W, "instrText"))).filter_map(|n| n.text()).collect()
            })
            .chain(["ADDIN ZOTERO_ITEM CSL_CITATION {broken".to_string()])
            .collect();
        let prefs = r#"<data data-version="3"><style id="http://www.zotero.org/styles/apa"/></data>"#;
        let body = serde_json::json!({ "cmd": "zotero", "codes": codes, "prefs": prefs, "store": "" }).to_string();
        let out = handle(&h, body.as_bytes());
        let l = lines(&out);
        assert_eq!(l[0], ["OK"]);
        assert_eq!(l[1], ["Z", "0", "n1"]);
        assert_eq!(l[2], ["Z", "1", "n2"]);
        let m = &l.iter().find(|x| x[0] == "M").unwrap()[1];
        assert!(m.starts_with("Converted 2 of 3 Zotero citation(s).") && m.contains("Style: APA 7th edition."), "{m}");
        assert!(m.is_ascii());
        let st = store::parse(&l.last().unwrap()[1].replace("\\\\", "\\")).unwrap();
        assert_eq!(st.style, "apa");
        assert_eq!(st.citations["n2"].items[0].id, "zotero-u-SYNTH006");
        assert_eq!(st.citations["n2"].items[0].locator.as_deref(), Some("4"));
        assert!(st.items.contains_key("zotero-u-SYNTH006"));
        // 没有 Zotero 设置、样式对不上：默认 GB/T
        let unknown = serde_json::json!({ "cmd": "zotero", "codes": codes, "prefs": r#"<data><style id="http://www.zotero.org/styles/nature"/></data>"#, "store": "" }).to_string();
        let l = lines(&handle(&h, unknown.as_bytes()));
        assert!(l.iter().any(|x| x[0] == "M" && x[1].contains("nature")));
        assert_eq!(store::parse(&l.last().unwrap()[1].replace("\\\\", "\\")).unwrap().style, styles::DEFAULT);
    }

    /// 新文档插入第一处引文：没有数据部件 → 新建（默认 GB/T 顺序编码），返回引文、书目、数据部件
    #[test]
    fn first_citation_in_a_new_document() {
        let h = host();
        let body = r#"{"cmd":"refresh","style":"","store":"","tags":["pith:cite:c1"],"add":{"citationID":"c1","items":[{"id":"rl-item-0003","locator":"17"}]}}"#;
        let out = handle(&h, body.as_bytes());
        let l = lines(&out);
        assert_eq!(l[0], ["OK"]);
        assert_eq!(l[1], ["C", "0", "", "[1:17]", "6:p"]);
        assert_eq!(l[2], ["B", "28", "1"]);
        assert_eq!(l[3][0], "E");
        assert_eq!(l[3][1], "[1]\\t王晓明, 李华. 合成数据中的政治效能感测量.", "制表符转义；中文姓名合成全名");
        assert_eq!(l[3][2], "13:,13:i,1:", "「[1]\\t王晓明, 李华. 」13 个、题名 13 个、句点 1 个");
        let s = &l[4];
        assert_eq!(s[0], "S");
        let xml = s[1].replace("\\\\", "\\");
        assert!(!xml.starts_with("<?xml"));
        let parsed = store::parse(&xml).unwrap();
        assert_eq!(parsed.style, super::styles::DEFAULT);
        assert!(parsed.items.contains_key("rl-item-0003") && parsed.citations.contains_key("c1"));
    }

    /// 已有数据部件：复制粘贴的重复引文给新 ID（不提示）、缺数据的报告（英文）
    #[test]
    fn refresh_existing_document() {
        let h = host();
        let mut s = DocStore::new("apa", fixture::NOW);
        s.citations.insert("a".into(), CitationData::new(vec![CiteItemRef::new("rl-item-0001")], fixture::NOW));
        let body = serde_json::json!({ "cmd": "refresh", "style": "", "store": store::serialize(&s), "tags": ["pith:cite:a", "pith:cite:a", "pith:cite:zz"], "add": null });
        let out = handle(&h, body.to_string().as_bytes());
        let l = lines(&out);
        assert_eq!(l[1][..3], ["C", "0", ""]);
        assert_eq!(l[2][..3], ["C", "1", "pith:cite:n1"]);
        let notes: Vec<&Vec<String>> = l.iter().filter(|x| x[0] == "N").collect();
        assert_eq!(notes.len(), 1, "只报缺数据的那处，换了新 ID 的不报");
        assert!(notes.iter().all(|n| n[1].is_ascii()), "Word 里的提示只用 ASCII");
        let xml = l.last().unwrap()[1].replace("\\\\", "\\");
        assert_eq!(store::parse(&xml).unwrap().style, "apa");
    }

    /// 没用过 Pith 的文档点 Refresh：不交回数据部件，文档不会因此变成改过的
    #[test]
    fn refresh_leaves_a_plain_document_alone() {
        let l = lines(&handle(&host(), br#"{"cmd":"refresh","style":"","store":"","tags":[]}"#));
        assert_eq!(l[0], ["OK"]);
        assert!(l.iter().all(|x| x[0] != "S"), "{l:?}");
    }

    #[test]
    fn style_switch_and_errors() {
        let h = host();
        let body = r#"{"cmd":"refresh","style":"chicago-author-date","store":"","tags":[]}"#;
        let out = handle(&h, body.as_bytes());
        let l = lines(&out);
        assert_eq!(l[1], ["B", "0", "1"]);
        assert_eq!(l[2], ["E", "(No citations yet)", "18:"]);
        assert!(store::parse(&l[3][1].replace("\\\\", "\\")).unwrap().style == "chicago-author-date");
        assert!(handle(&h, br#"{"cmd":"refresh","style":"nope","store":"","tags":[]}"#).starts_with("ERR\tUnknown citation style"));
        let newer = r#"{"cmd":"refresh","store":"<p:citations xmlns:p=\"urn:pith:citations:v1\" version=\"7\"><p:json>{}</p:json></p:citations>","tags":[]}"#;
        assert!(handle(&h, newer.as_bytes()).starts_with("ERR\tThis document was written by a newer version of Pith"));
    }

    #[test]
    fn escaping_and_format() {
        assert_eq!(esc("a\\b\tc\nd\re"), "a\\\\b\\tc\\nd\\re");
        let runs = [Run { text: "𝑥y".into(), italic: true, sup: true, ..Run::default() }, Run::plain("z")];
        assert_eq!(fmt(&runs), "3:ip,1:");
    }

    /// 前缀、后缀、省作者：小窗交来的原样到宏手里，宏交回来进数据部件、进排版，再编辑时带回小窗
    #[test]
    fn affixes_go_round() {
        let item = CiteItemRef { prefix: Some("参见".into()), suffix: Some("等".into()), suppress: true, ..CiteItemRef::new("rl-item-0001") };
        let h = Fake { outcome: PickOutcome::Items(vec![item.clone()]), ..host() };
        let l = lines(&handle(&h, br#"{"cmd":"pick","edit":"","store":""}"#));
        assert_eq!(l[1], ["P", r#"[{"id":"rl-item-0001","prefix":"参见","suffix":"等","suppress-author":true}]"#]);
        let add: Value = serde_json::from_str(&l[1][1]).unwrap();
        let body = serde_json::json!({ "cmd": "refresh", "store": "", "tags": ["pith:cite:c1"], "add": { "citationID": "c1", "items": add } });
        let l = lines(&handle(&h, body.to_string().as_bytes()));
        assert_eq!(l[1][3], "[参见1等]");
        let xml = l.last().unwrap()[1].replace("\\\\", "\\");
        handle(&h, serde_json::json!({ "cmd": "pick", "edit": "c1", "store": xml }).to_string().as_bytes());
        assert_eq!(h.asked.borrow().clone().unwrap().editing.unwrap(), vec![item]);
    }

    fn check_body(s: &DocStore, tags: &[&str], texts: Value, bibs: Value) -> Vec<u8> {
        serde_json::json!({ "cmd": "check", "store": store::serialize_bare(s), "tags": tags, "texts": texts, "bibs": bibs }).to_string().into_bytes()
    }

    #[test]
    fn check_lists_problems_and_says_so_when_there_are_none() {
        let mut h = host();
        let mut s = DocStore::new("apa", fixture::NOW);
        s.citations.insert("a".into(), CitationData::new(vec![CiteItemRef::new("rl-item-0002")], fixture::NOW));
        s.citations.insert("b".into(), CitationData::new(vec![CiteItemRef::new("gone")], fixture::NOW));
        s.items.insert("gone".into(), serde_json::json!({ "id": "gone", "type": "book", "author": [{ "literal": "王晓明" }], "title": "旧书", "publisher": "社" }));
        let bib = serde_json::json!(["[1]\tHalvorsen. The architecture of evidence."]);
        let l = lines(&handle(&h, &check_body(&s, &["pith:cite:a"], serde_json::json!(["[1]"]), bib.clone())));
        assert_eq!(l, [vec!["OK"], vec!["K", "", "No problems"]]);
        let skipped = lines(&handle(&h, &check_body(&s, &["pith:cite:a"], serde_json::json!([null]), serde_json::json!([null]))));
        assert_eq!(skipped[1..], [vec!["K", "", "Tracked changes: 2 unchecked"]]);
        h.trashed.insert("rl-item-0002".into());
        let l = lines(&handle(&h, &check_body(&s, &["pith:cite:a", "pith:cite:b"], serde_json::json!(["[1]", null]), serde_json::json!([]))));
        assert_eq!(l[1..], [
            vec!["K", "", "Tracked changes: 1 unchecked"],
            vec!["K", "", "No bibliography"],
            vec!["K", "0", "Halvorsen 2018: in the Pith Trash"],
            vec!["K", "1", "王晓明, 旧书: not in your Pith library, no year"],
        ]);
        let l = lines(&handle(&h, &check_body(&s, &["pith:cite:a"], serde_json::json!(["[1]"]), serde_json::json!(["old"]))));
        assert_eq!(l[1], ["K", "B", "Not up to date: click Refresh"]);
        assert_eq!(handle(&h, br#"{"cmd":"check"}"#), "OK\nK\t\tNo Pith citations");
        s.style = "http://x/nope".into();
        assert!(handle(&h, &check_body(&s, &["pith:cite:a"], serde_json::json!([]), bib)).starts_with("ERR\tThis document uses a citation style"));
    }

    /// 问题很多时只列前面的
    #[test]
    fn check_keeps_the_list_short() {
        let s = DocStore::new("apa", fixture::NOW);
        let tags: Vec<String> = (0..CHECK_ROWS + 5).map(|i| format!("pith:cite:lost{i}")).collect();
        let tags: Vec<&str> = tags.iter().map(String::as_str).collect();
        let l = lines(&handle(&host(), &check_body(&s, &tags, serde_json::json!([]), serde_json::json!([null]))));
        assert_eq!(l[1], ["K", "", "Tracked changes: 1 unchecked"]);
        assert_eq!(l.len(), 2 + CHECK_ROWS + 1);
        assert_eq!(l.last().unwrap(), &["K", "", "5 more"]);
    }

    /// 菜单是一段 XML：导入的样式名、文献题名里的怪字符不能把它弄坏
    #[test]
    fn menu_labels_are_clean() {
        let mut s = DocStore::new("apa", fixture::NOW);
        s.citations.insert("a".into(), CitationData::new(vec![CiteItemRef::new("gone")], fixture::NOW));
        s.items.insert("gone".into(), serde_json::json!({ "id": "gone", "type": "book", "author": [{ "literal": "A\u{b}cme\r\nLab" }], "title": "T", "publisher": "P" }));
        let l = lines(&handle(&host(), &check_body(&s, &["pith:cite:a"], serde_json::json!([null]), serde_json::json!([null]))));
        assert_eq!(l[1..], [vec!["K", "", "Tracked changes: 2 unchecked"], vec!["K", "0", "Acme Lab, T: not in your Pith library, no year"]]);
        assert_eq!(label(" A\u{1}\u{fffe}\t b\n"), "A b");
    }

    /// 交稿副本：写在原稿旁边、不覆盖、原稿不动；打开等宏再来要，编号只用一次
    #[test]
    fn final_copy_goes_beside_the_original() {
        let tmp = crate::db::tests::temp_dir("word-final");
        let dir = tmp.canonicalize().unwrap();
        let src = dir.join("My thesis v1.2.docx");
        let original = fixture::seed("apa", true);
        std::fs::write(&src, &original).unwrap();
        let h = host();
        let ask = |p: &Path| handle(&h, serde_json::json!({ "cmd": "final", "path": p }).to_string().as_bytes());
        assert_eq!(ask(&src), "OK\nF\tMy thesis v1.2 (Final).docx\tn1");
        let first = std::fs::read(dir.join("My thesis v1.2 (Final).docx")).unwrap();
        assert_eq!(first, flatten::flatten(&original).unwrap());
        assert_eq!(ask(&src), "OK\nF\tMy thesis v1.2 (Final 2).docx\tn2");
        assert!(h.opened.borrow().is_empty(), "宏还没跑完，Word 不收打开文件的事件");
        let open = |id: &str| handle(&h, serde_json::json!({ "cmd": "open", "id": id }).to_string().as_bytes());
        assert_eq!((open("n1").as_str(), open("n2").as_str()), ("OK", "OK"));
        assert!(open("n1").starts_with("ERR\t"), "编号只用一次");
        assert_eq!(*h.opened.borrow(), [dir.join("My thesis v1.2 (Final).docx"), dir.join("My thesis v1.2 (Final 2).docx")]);
        assert_eq!(std::fs::read(&src).unwrap(), original);
        // 做不了的：说原因，不留下文件
        assert_eq!(ask(&dir.join("My thesis v1.2 (Final).docx")), "ERR\tThis document has no Pith citations.");
        let old = dir.join("old.doc");
        std::fs::write(&old, [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1]).unwrap();
        assert!(ask(&old).starts_with("ERR\tFinal Copy needs a .docx file"));
        assert!(ask(&dir.join("nowhere.docx")).starts_with("ERR\tPith could not find this document"));
        assert!(ask(Path::new("")).starts_with("ERR\tSave this document first"));
        assert!(ask(Path::new("https://d.docs.live.net/x/a.docx")).starts_with("ERR\tFinal Copy needs a file on this Mac"));
        use std::os::unix::fs::PermissionsExt;
        let locked = dir.join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::copy(&src, locked.join("a.docx")).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
        let denied = ask(&locked.join("a.docx"));
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(denied.starts_with("ERR\tmacOS did not let Pith write to this folder") && denied.is_ascii(), "{denied}");
        assert_eq!(std::fs::read_dir(&locked).unwrap().count(), 1);
        assert!(h.held.borrow().is_empty() && h.opened.borrow().len() == 2);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 5);
    }

    #[test]
    fn final_copy_accepts_only_docx_case_insensitively() {
        let dir = crate::db::tests::temp_dir("word-final-ext");
        let original = fixture::seed("apa", true);
        let h = host();
        let ask = |p: &Path| handle(&h, serde_json::json!({ "cmd": "final", "path": p }).to_string().as_bytes());
        for ext in ["docm", "dotx", "dotm"] {
            let other = dir.join(format!("draft.{ext}"));
            std::fs::write(&other, &original).unwrap();
            assert!(ask(&other).starts_with("ERR\tFinal Copy needs a .docx file"));
        }
        let upper = dir.join("paper.DOCX");
        std::fs::write(&upper, &original).unwrap();
        assert_eq!(ask(&upper), "OK\nF\tpaper (Final).DOCX\tn1");
        assert_eq!(dir.read_dir().unwrap().count(), 5);
    }

    /// Zotero、Pith 的数据目录里不写；老写法的冒号路径认得
    #[test]
    fn final_copy_stays_out_of_private_folders_and_reads_old_paths() {
        let tmp = crate::db::tests::temp_dir("word-final-places");
        let home = tmp.canonicalize().unwrap();
        let h = Fake { home: home.clone(), ..host() };
        let ask = |p: &str| handle(&h, serde_json::json!({ "cmd": "final", "path": p }).to_string().as_bytes());
        let put = |folder: &str| {
            let d = home.join(folder);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("a.docx"), fixture::seed("apa", true)).unwrap();
            d
        };
        for folder in ["Zotero/storage/X", "Pith/files", "data/files"] {
            let d = put(folder);
            let r = ask(&d.join("a.docx").to_string_lossy());
            assert!(r.starts_with("ERR\tThis document is kept in a folder Pith does not write to") && r.is_ascii(), "{folder}：{r}");
            // 链接绕不过去
            let link = home.join("link.docx");
            std::os::unix::fs::symlink(d.join("a.docx"), &link).unwrap();
            assert!(ask(&link.to_string_lossy()).starts_with("ERR\tThis document is kept"));
            std::fs::remove_file(&link).unwrap();
            assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        }
        let ok = put("Documents");
        let hfs = format!("Macintosh HD{}", ok.join("a.docx").to_string_lossy().replace('/', ":"));
        assert_eq!(ask(&hfs), "OK\nF\ta (Final).docx\tn1");
        assert!(ok.join("a (Final).docx").exists());
        assert!(ask("Document1").starts_with("ERR\tSave this document first"));
    }
}
