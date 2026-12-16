//! 整理页面、填表、签名、去掉密码、设密码：都交给 engine-pdf 的 `edit::apply`，
//! 原文件永远不动。
//! - 整理、填表、签名、去掉密码：另存成同一条文献下的新附件（标题后面写「整理过」「填好的」「签好的」「去掉密码」）；
//!   原附件在库里的标注复制一份到新附件、跟着页走：删掉的页上的不带，挪了的页跟着挪，复制的页每份都带；
//!   转了的页不用改坐标（PDF 的旋转不改页上的坐标）。PDF 文件自带的标注（`is_external`）本来就在文件里，不复制。
//! - 设密码：另存到站主选的地方（给别人的加锁副本），不进文献库：加了密码的附件后台读不了字、进不了知识库。
//! - 有表单的 PDF 调整了页序或旋转，引擎要先把表单烧平（`Save::flatten`）：自动烧平，告诉站主。
//! - 有密码的 PDF 只能「去掉密码」（要权限密码），别的改动先去掉密码再做。

use super::{Annotation, trash_reason};
use crate::common::{Tx, err, new_uid};
use crate::edit;
use crate::search::DocRef;
use crate::text;
use engine_pdf::edit::{Lock, Permissions, Pick, Plan, Save};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zeroize::Zeroizing;

/// 改出来的是哪种（新附件标题后面的字）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Made {
    Organized,
    Filled,
    Signed,
    Unlocked,
}

impl Made {
    pub fn suffix(self) -> &'static str {
        match self {
            Made::Organized => "整理过",
            Made::Filled => "填好的",
            Made::Signed => "签好的",
            Made::Unlocked => "去掉密码",
        }
    }
}

const SUFFIXES: [&str; 4] = ["整理过", "填好的", "签好的", "去掉密码"];

/// 附件名后面是不是 Pith 另存时加的「（整理过）」之类：交回那一个（知识库里同一条文献的几份 PDF 靠它分开）
pub fn made_suffix(name: &str) -> Option<&'static str> {
    let base = name.trim().trim_end_matches(".pdf").trim_end();
    SUFFIXES.into_iter().find(|s| base.ends_with(&format!("（{s}）")))
}

/// 界面交来的：改成什么（套件的改动单，和 Rust 的 `Plan` 一一对应）、插入的别的 PDF
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyRequest {
    pub made: Made,
    #[serde(default)]
    pub plan: Plan,
    /// 插入的别的 PDF（本机路径）：第 i 个是改动单里的来源 i + 1
    #[serde(default)]
    pub sources: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Copied {
    pub id: i64,
    pub title: String,
    /// 复制过去几条库里的标注
    pub annotations: usize,
    /// 表单烧平了（调整页序时）
    pub flattened: bool,
}

/// 设密码：另存到 path
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LockRequest {
    pub path: String,
    pub password: String,
    /// true：谁都能打开，打印、复制、修改要密码；false：打开就要密码
    #[serde(default)]
    pub restrict: bool,
    /// 带上库里的标注
    #[serde(default)]
    pub with_marks: bool,
}

fn engine_err(e: engine_pdf::Error) -> String {
    match e {
        engine_pdf::Error::Locked => "这份 PDF 有密码，请先输入密码打开".into(),
        engine_pdf::Error::WrongPassword => "PDF 密码不对".into(),
        engine_pdf::Error::OwnerPasswordRequired => "这份 PDF 设了权限密码：要用权限密码（不是打开密码）才能改，请在「去掉密码」里输入它".into(),
        e => e.to_string(),
    }
}

/// 打开 PDF（有密码就用密码）
pub fn open(bytes: &[u8], password: Option<&Zeroizing<String>>) -> Result<engine_pdf::Document, String> {
    match password.filter(|p| !p.is_empty()) {
        Some(p) => engine_pdf::Document::from_bytes_with_password(bytes, p),
        None => engine_pdf::Document::from_bytes(bytes),
    }
    .map_err(|e| match e {
        engine_pdf::Error::Locked => "这份 PDF 有密码，请先输入密码打开".to_string(),
        engine_pdf::Error::WrongPassword => "PDF 密码不对".to_string(),
        e => format!("PDF 打不开：{e}"),
    })
}

/// 照改动单另存一份新 PDF 的字节。交回（字节, 表单烧平了没有, 原文件几页）
pub fn make(bytes: &[u8], password: Option<&Zeroizing<String>>, req: &CopyRequest) -> Result<(Vec<u8>, bool, u32), String> {
    let doc = open(bytes, password)?;
    let total = doc.page_count();
    let encrypted = doc.info().encrypted;
    let mut save = Save::default();
    let mut plan = Plan::default();
    if req.made == Made::Unlocked {
        if !encrypted {
            return Err("这份 PDF 没有密码".into());
        }
        save.remove_password = true;
    } else {
        if encrypted {
            return Err("这份 PDF 有密码：先在「⋯」里「去掉密码」存一份，再在那一份上改".into());
        }
        // 只收界面会交的几样（页序、目录、填表、签名的图、删 PDF 自带的标注）
        plan.pages = req.plan.pages.clone();
        plan.outline = req.plan.outline.clone();
        plan.fill = req.plan.fill.clone();
        plan.add = req.plan.add.clone();
        plan.remove = req.plan.remove.clone();
        if plan == Plan::default() {
            return Err("没有改动".into());
        }
    }
    if req.sources.len() > 20 {
        return Err("一次最多插入 20 份 PDF".into());
    }
    let others: Vec<engine_pdf::Document> = req
        .sources
        .iter()
        .map(|p| {
            let b = std::fs::read(p).map_err(|e| format!("读不了插入的 PDF：{e}"))?;
            open(&b, None).map_err(|e| format!("插入的 PDF：{e}"))
        })
        .collect::<Result<_, _>>()?;
    let refs: Vec<&engine_pdf::Document> = others.iter().collect();
    let cancel = engine_pdf::Cancel::new();
    match engine_pdf::edit::apply(&doc, &refs, &plan, &save, &cancel) {
        Ok(out) => Ok((out, false, total)),
        Err(engine_pdf::Error::FormEditUnavailable) => {
            save.flatten = true;
            engine_pdf::edit::apply(&doc, &refs, &plan, &save, &cancel).map(|out| (out, true, total)).map_err(engine_err)
        }
        Err(e) => Err(engine_err(e)),
    }
}

/// 原文件的物理页 → 新文件里的物理页（一页复制了几份就有几项；删掉的页没有）。页序没改：一一对应
pub fn page_map(pages: Option<&[Pick]>, total: u32) -> Vec<(u32, u32)> {
    match pages {
        None => (1..=total).map(|p| (p, p)).collect(),
        Some(picks) => picks.iter().zip(1..).filter(|(p, _)| p.source == 0).map(|(p, at)| (p.page, at)).collect(),
    }
}

/// 新附件的标题：原来的标题去掉 .pdf 和以前加的「（整理过）」之类，再加这一次的
pub fn copy_title(original: &str, made: Made) -> String {
    let mut base = original.trim().to_string();
    if base.to_ascii_lowercase().ends_with(".pdf") {
        base.truncate(base.len() - 4);
    }
    loop {
        let before = base.len();
        for s in SUFFIXES {
            if let Some(b) = base.strip_suffix(&format!("（{s}）")) {
                base = b.trim_end().to_string();
            }
        }
        if base.len() == before {
            break;
        }
    }
    if base.is_empty() {
        base = "PDF".into();
    }
    format!("{base}（{}）", made.suffix())
}

/// 把 from 上库里的标注复制到 to，照 map 换页；labels[i] 是新文件第 i + 1 页的页标签。交回复制了几条
pub fn copy_annotations(c: &Connection, from: i64, to: i64, map: &[(u32, u32)], labels: &[Option<String>]) -> Result<usize, String> {
    type Row = (i64, String, i64, String, String, Option<String>, Option<String>, Option<String>, Option<String>);
    let rows: Vec<Row> = {
        let mut st = c
            .prepare(
                "SELECT id, kind, page_index, position, sort_key, text, comment, color, author_name FROM annotations
                  WHERE attachment_id = ?1 AND deleted_at IS NULL AND is_external = 0 ORDER BY sort_key, id",
            )
            .map_err(err)?;
        st.query_map([from], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?)))
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?
    };
    let now = text::now_iso();
    let mut n = 0;
    for (id, kind, page_index, position, sort_key, txt, comment, color, author) in rows {
        let old = u32::try_from(page_index + 1).unwrap_or(0);
        let pos: Value = serde_json::from_str(&position).unwrap_or(Value::Null);
        // 跨到下一页的文字标注（Zotero 的 nextPageRects）：新文件里下一页还紧跟着就整条复制；
        // 跟不上了（删了、挪开了）就拆开：这一页的一条，下一页那一截在它新的位置上另成一条
        let next = pos.get("nextPageRects").cloned().filter(|_| matches!(kind.as_str(), "highlight" | "underline" | "strikeout"));
        let mapped = |o: u32, to: u32| map.iter().any(|&(a, b)| a == o && b == to);
        let mut copies: Vec<(u32, Value)> = Vec::new();
        for &(_, new) in map.iter().filter(|(o, _)| *o == old) {
            let mut p = pos.clone();
            if let (Some(o), true) = (p.as_object_mut(), next.is_some() && !mapped(old + 1, new + 1)) {
                o.remove("nextPageRects");
            }
            copies.push((new, p));
        }
        if let Some(next) = &next {
            for &(_, new) in map.iter().filter(|(o, _)| *o == old + 1) {
                if new > 1 && mapped(old, new - 1) {
                    continue;
                }
                let mut p = pos.clone();
                if let Some(o) = p.as_object_mut() {
                    o.remove("nextPageRects");
                    o.insert("rects".into(), next.clone());
                }
                copies.push((new, p));
            }
        }
        for (new, mut pos) in copies {
            let index = i64::from(new) - 1;
            if let Some(o) = pos.as_object_mut() {
                o.insert("pageIndex".into(), index.into());
            }
            // 排序键的头 5 位是页
            let key = match sort_key.split_once('|') {
                Some((_, rest)) => format!("{:05}|{rest}", index.clamp(0, 99_999)),
                None => sort_key.clone(),
            };
            let label = labels.get(index as usize).cloned().flatten();
            c.execute(
                "INSERT INTO annotations (uid, attachment_id, kind, page_index, page_label, position, sort_key, text, comment, color, author_name, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12)",
                params![new_uid()?, to, kind, index, label, pos.to_string(), key, txt, comment, color, author, now],
            )
            .map_err(err)?;
            let copied = c.last_insert_rowid();
            c.execute(
                "INSERT INTO annotation_tags (annotation_id, tag_id, kind) SELECT ?1, tag_id, kind FROM annotation_tags WHERE annotation_id = ?2",
                params![copied, id],
            )
            .map_err(err)?;
            n += 1;
        }
    }
    Ok(n)
}

/// 新文件存成 from 那条文献下的新附件：附件的标签、（独立附件的）集合也带上；库里的标注照 map 复制过去
pub fn save_as_attachment(c: &Connection, studio: &crate::studio::Studio, from: i64, out: &[u8], made: Made, map: &[(u32, u32)], flattened: bool) -> Result<(Copied, Vec<DocRef>), String> {
    if let Some(why) = trash_reason(c, from)? {
        return Err(why.replace("只能阅读；恢复后才能加标注", "恢复后才能另存"));
    }
    let (item, original): (Option<i64>, Option<String>) =
        c.query_row("SELECT item_id, COALESCE(title, original_name) FROM attachments WHERE id = ?1", [from], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
    let title = copy_title(original.as_deref().unwrap_or("PDF"), made);
    let name = format!("{}.pdf", title.replace(['/', ':'], " "));
    // 新文件的页标签（复制过去的标注写印刷的页码）
    let labels: Vec<Option<String>> = match engine_pdf::Document::from_bytes(out) {
        Ok(d) => (1..=d.page_count()).map(|p| d.label(p)).collect(),
        Err(_) => Vec::new(),
    };
    let dir = std::env::temp_dir().join(format!("pith-copy-{}", new_uid()?));
    std::fs::create_dir_all(&dir).map_err(|e| format!("存不了临时文件：{e}"))?;
    let tmp = dir.join("copy.pdf");
    let result = (|| {
        std::fs::write(&tmp, out).map_err(|e| format!("存不了临时文件：{e}"))?;
        let tx = Tx::begin(c)?;
        // 外面这层事务没成时，放进 Library 的新文件也撤掉，不留没人认的文件
        let (sha, _) = zotero_import::util::hash_file(&tmp).map_err(|e| format!("读不了临时文件：{e}"))?;
        let staged = crate::originals::stage(studio, &tmp, &sha)?;
        let (id, mut refs, placed) = edit::attachment_add_stored(&tx, studio, item, staged, "pdf", &name, &title)?;
        let rest = (|| -> Result<_, String> {
            tx.execute("INSERT INTO attachment_tags (attachment_id, tag_id, kind) SELECT ?1, tag_id, kind FROM attachment_tags WHERE attachment_id = ?2", params![id, from])
                .map_err(err)?;
            if item.is_none() {
                tx.execute("INSERT INTO collection_attachments (collection_id, attachment_id) SELECT collection_id, ?1 FROM collection_attachments WHERE attachment_id = ?2", params![id, from])
                    .map_err(err)?;
            }
            let annotations = copy_annotations(&tx, from, id, map, &labels)?;
            tx.commit()?;
            Ok(annotations)
        })();
        let annotations = rest.inspect_err(|_| placed.undo(studio))?;
        if let Some(i) = item {
            refs.push(DocRef::item(i));
        }
        Ok((Copied { id, title: title.clone(), annotations, flattened }, refs))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// 设密码：交回加了锁的副本的字节（原文件不动）。with_marks：库里的标注也加进去
pub fn locked(bytes: &[u8], password: Option<&Zeroizing<String>>, req: &LockRequest, marks: &[Annotation]) -> Result<Vec<u8>, String> {
    let pw = req.password.trim();
    if pw.is_empty() {
        return Err("密码不能是空的".into());
    }
    if pw.chars().count() > 120 {
        return Err("密码太长".into());
    }
    let doc = open(bytes, password)?;
    let mut plan = Plan::default();
    if req.with_marks {
        let total = doc.page_count();
        plan.add = marks.iter().flat_map(super::export::marks).filter(|m| m.page <= total).collect();
    }
    let pw = Zeroizing::new(pw.to_string());
    // 引擎要权限密码和打开密码不一样：打开要密码时权限密码随机生成（打开的人什么都能做，只是改不了密码）
    let lock = if req.restrict {
        Lock { owner: pw, user: None, permissions: Permissions { print: false, copy: false, modify: false, annotate: false } }
    } else {
        Lock { owner: Zeroizing::new(format!("{}{}", new_uid()?, new_uid()?)), user: Some(pw), permissions: Permissions::default() }
    };
    let save = Save { lock: Some(lock), ..Default::default() };
    engine_pdf::edit::apply(&doc, &[], &plan, &save, &engine_pdf::Cancel::new()).map_err(engine_err)
}

/// 阅读器整理、填表时要的：页数、有没有密码、表单的字段（套件的 `captureFields` 用）、PDF 自己的目录（改目录用）
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfInfo {
    pub pages: u32,
    pub encrypted: bool,
    pub fields: Vec<engine_pdf::edit::Field>,
    pub outline: Vec<engine_pdf::edit::OutlineItem>,
}

pub fn info(bytes: &[u8], password: Option<&Zeroizing<String>>) -> Result<PdfInfo, String> {
    let doc = open(bytes, password)?;
    let fields = doc.fields(&engine_pdf::Cancel::new()).map_err(engine_err)?;
    Ok(PdfInfo { pages: doc.page_count(), encrypted: doc.info().encrypted, fields, outline: doc.outline() })
}
