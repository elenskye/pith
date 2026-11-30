//! EPUB：拼好的书的样子（块、目录项、一份份正文）和 `text` 用的几个小工具。1.3.0 第 4 期起读 EPUB 交给 engine-txt
//! （`epub_engine`，Pith `decisions/0044`；以前在这里的容器、目录、页码表、块的读法和 `markup` 删了，引擎就是从它们搬过去的，
//! 换之前三份夹具和十本真书解析出的文本逐段一样）。哪一块是正文、旁注、注释，段落号怎么编，在 `text` 里。

use std::collections::BTreeMap;

/// 一个目录项
#[derive(Clone, Debug, PartialEq)]
pub struct TocEntry {
    pub label: String,
    /// 在压缩包里的完整路径
    pub file: String,
    pub fragment: Option<String>,
    /// 从 1 起
    pub depth: u32,
}

/// 块：一段文字（段落、标题、列表项……）和它的位置信息
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    /// 块元素的名字（p、h2、blockquote、li……）
    pub tag: String,
    /// 外层的块元素（由外到里），认旁注、注释用
    pub ancestors: Vec<String>,
    /// 自己和外层元素的 epub:type / role（小写）
    pub semantics: Vec<String>,
    pub text: String,
    /// 块里出现的 id 和它们在文字里的位置（按字符）
    pub ids: Vec<(String, usize)>,
    /// 注释的引用标记（上标的「［1］」等）：不进正文，记下位置、标记和指向
    pub noterefs: Vec<NoteRef>,
    /// 段内分页：位置（按字符）和页码
    pub pages: Vec<(usize, String)>,
    /// 全是粗体或链接（中文版的章名是这种 `<p>`）
    pub emphatic: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NoteRef {
    pub at: usize,
    pub marker: String,
    /// 指向的 (文件, id)
    pub target: Option<(String, String)>,
}

/// 一份正文
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub file: String,
    pub blocks: Vec<Block>,
    /// 出现在第一块之前、或不在任何块里的 id → 归到哪一块（下标）
    pub loose_ids: Vec<(String, usize)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Book {
    pub title: String,
    pub language: String,
    pub creators: Vec<String>,
    pub publisher: String,
    pub date: String,
    pub identifiers: Vec<String>,
    pub toc: Vec<TocEntry>,
    /// 按书脊顺序
    pub docs: Vec<Doc>,
    /// 页码从哪来：page-list / page-map / ncx-pagelist / anchors / none
    pub page_source: String,
    pub warnings: Vec<String>,
}

/// 读一本 EPUB（压缩包的字节）：交给 engine-txt
pub fn read(bytes: &[u8]) -> Result<Book, String> {
    crate::epub_engine::read(bytes)
}

/// 注释引用的标记：［1］ [1] (1) 1 * † ‡
pub fn note_marker(text: &str) -> Option<String> {
    let t = text.trim();
    let inner = t.trim_start_matches(['［', '[', '(', '（', '〔']).trim_end_matches(['］', ']', ')', '）', '〕']).trim();
    if !inner.is_empty() && inner.len() <= 4 && inner.chars().all(|c| c.is_ascii_digit()) {
        return Some(inner.to_string());
    }
    if !t.is_empty() && t.chars().all(|c| matches!(c, '*' | '†' | '‡' | '§')) && t.chars().count() <= 3 {
        return Some(t.to_string());
    }
    None
}

/// 块里有没有这个 id（目录项的 #片段 落在哪一块）
pub fn block_with_id(doc: &Doc, id: &str) -> Option<usize> {
    doc.blocks.iter().position(|b| b.ids.iter().any(|(x, _)| x == id))
}

/// 所有被注释引用指向的 (文件, id)
pub fn note_targets(book: &Book) -> BTreeMap<(String, String), String> {
    let mut out = BTreeMap::new();
    for d in &book.docs {
        for b in &d.blocks {
            for r in &b.noterefs {
                if let Some(t) = &r.target {
                    out.insert(t.clone(), r.marker.clone());
                }
            }
        }
    }
    out
}
