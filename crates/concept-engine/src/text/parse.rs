//! EPUB 的目录、书脊和原文块转换为文本层。

use std::collections::HashMap;

use crate::epub::{self, Block};
use super::{Text, Numbering, Unit, UnitKind, Role, Paragraph, PageBreak, PARSER_VERSION, STALE_PAGE, is_cjk};
use super::labels::{Label, classify, title_like, page_like, bare_introduction, ends_sentence};

fn page_weight(text: &str) -> usize {
    text.chars().map(|c| if is_cjk(c) { 3 } else { 1 }).sum()
}

struct Entry {
    toc_index: usize,
    label: String,
    depth: u32,
    pos: usize,
}

/// 解析一本 EPUB。`numbering` 为空时按目录自动选（有篇、章两层用 Glasgow 式）
pub fn from_epub(bytes: &[u8], numbering: Option<Numbering>) -> Result<Text, String> {
    let book = epub::read(bytes)?;
    Ok(from_book(&book, numbering))
}

pub fn from_book(book: &epub::Book, numbering: Option<Numbering>) -> Text {
    // 所有块按书脊顺序排平
    let mut flat: Vec<&Block> = Vec::new();
    let mut doc_start: HashMap<&str, usize> = HashMap::new();
    for d in &book.docs {
        doc_start.insert(d.file.as_str(), flat.len());
        flat.extend(d.blocks.iter());
    }
    let mut warnings = book.warnings.clone();
    // 目录项 → 在平铺块里的起点
    let mut entries: Vec<Entry> = Vec::new();
    let mut skipped = 0;
    for (i, e) in book.toc.iter().enumerate() {
        let Some(doc) = book.docs.iter().find(|d| d.file == e.file) else {
            skipped += 1;
            continue;
        };
        let start = doc_start[doc.file.as_str()];
        let offset = match &e.fragment {
            Some(f) => epub::block_with_id(doc, f).or_else(|| doc.loose_ids.iter().find(|(x, _)| x == f).map(|_| 0)).unwrap_or(0),
            None => 0,
        };
        entries.push(Entry { toc_index: i, label: e.label.trim().to_string(), depth: e.depth, pos: start + offset });
    }
    if skipped > 0 {
        warnings.push(format!("目录里有 {skipped} 项指向书脊以外的文件，跳过。"));
    }
    // 单元：目录项（按目录顺序，记上下级）
    let mut units: Vec<Unit> = Vec::new();
    let mut labels: Vec<Label> = Vec::new();
    let mut stack: Vec<(u32, usize)> = Vec::new();
    for e in &entries {
        while stack.last().is_some_and(|(d, _)| *d >= e.depth) {
            stack.pop();
        }
        let parent = stack.last().map(|(_, i)| *i);
        let index = units.len();
        units.push(Unit { index, kind: UnitKind::Part, label: e.label.clone(), key: String::new(), depth: e.depth, parent, book: None, chapter: None });
        labels.push(classify(&e.label));
        stack.push((e.depth, index));
    }
    // 定种类：上一层是导读 / 注释 / 前后附的跟着它
    let has_descendant = |units: &[Unit], labels: &[Label], i: usize, want: &dyn Fn(Label) -> bool| -> bool {
        (i + 1..units.len()).take_while(|j| units[*j].depth > units[i].depth).any(|j| want(labels[j]))
    };
    // 目录是平的（篇和章同一层，Penguin 第二册）：章跟着前面最近的同层的篇。
    // 同层的篇比上一层的篇近（中文版的目录把第五编放在第四编下面，第五编后面同层的「第三章」是第五编的）
    let mut flat_book: Option<(u32, Option<usize>, Option<u32>)> = None;
    // 平铺的目录里「Footnotes」后面同层的「Page 60」和夹在中间的章名：注释的小目录
    let mut flat_notes: Option<(u32, Option<usize>)> = None;
    // 书名页（单元名就是书名）：它自己名下的段落算前后附
    let mut title_page = vec![false; units.len()];
    let structural = |l: Label| matches!(l, Label::Book(_) | Label::Chapter(_));
    for i in 0..units.len() {
        let parent_kind = units[i].parent.map(|p| units[p].kind);
        let in_chapter = ancestors(&units, i).any(|a| units[a].kind == UnitKind::Chapter);
        let level = (units[i].depth, units[i].parent);
        let flat_no = flat_book.filter(|(d, p, _)| (*d, *p) == level).map(|(_, _, b)| b);
        let in_book = flat_no.is_some() || ancestors(&units, i).any(|a| units[a].kind == UnitKind::Book);
        let book_no = match flat_no {
            Some(b) => b,
            None => ancestors(&units, i).find(|a| units[*a].kind == UnitKind::Book).and_then(|a| units[a].book),
        };
        // 同层后面第一个不是篇、章的单元
        let next_plain = (i + 1..units.len()).take_while(|j| units[*j].depth >= level.0).filter(|j| (units[*j].depth, units[*j].parent) == level).find(|j| !structural(labels[*j]));
        let notes_index = flat_notes == Some(level) && (page_like(&units[i].label) || (structural(labels[i]) && next_plain.is_some_and(|j| page_like(&units[j].label))));
        if flat_notes == Some(level) && !notes_index {
            flat_notes = None;
        }
        let is_title = labels[i] == Label::Other && !in_chapter && title_like(&units[i].label, &book.title);
        // 编者的导读：光写着「Introduction」、不在任何一篇里，后面隔着目录、注释、书名页才到正文
        let editors_intro = labels[i] == Label::Other && !in_book && !in_chapter && bare_introduction(&units[i].label) && {
            let next = (i + 1..units.len()).find(|j| structural(labels[*j]));
            next.is_some_and(|n| (i + 1..n).any(|j| matches!(labels[j], Label::Matter | Label::Notes | Label::Guide) || title_like(&units[j].label, &book.title)))
        };
        let kind = match (parent_kind, labels[i]) {
            (Some(k @ (UnitKind::Guide | UnitKind::Notes | UnitKind::Matter)), _) => k,
            _ if notes_index => UnitKind::Notes,
            _ if editors_intro => UnitKind::Guide,
            (_, Label::Guide) => UnitKind::Guide,
            (_, Label::Notes) => {
                flat_notes = Some(level);
                UnitKind::Notes
            }
            (_, Label::Matter) => UnitKind::Matter,
            (_, Label::Book(n)) => {
                units[i].book = n;
                flat_book = Some((units[i].depth, units[i].parent, n));
                UnitKind::Book
            }
            (_, Label::Chapter(n)) => {
                units[i].chapter = n;
                units[i].book = book_no;
                UnitKind::Chapter
            }
            (_, Label::Section | Label::Other) if in_chapter => UnitKind::Section,
            (_, Label::Section | Label::Other) => {
                if has_descendant(&units, &labels, i, &|l| matches!(l, Label::Book(_) | Label::Chapter(_))) {
                    title_page[i] = is_title;
                    UnitKind::Container
                } else if is_title {
                    UnitKind::Matter
                } else {
                    units[i].book = book_no;
                    UnitKind::Part
                }
            }
        };
        units[i].kind = kind;
    }
    // 章的序号没读出来的，按在本篇里的顺序补
    let mut counters: HashMap<Option<usize>, u32> = HashMap::new();
    for i in 0..units.len() {
        if units[i].kind == UnitKind::Chapter {
            let book_unit = ancestors(&units, i).find(|a| units[*a].kind == UnitKind::Book);
            let c = counters.entry(book_unit).or_insert(0);
            *c += 1;
            if units[i].chapter.is_none() {
                units[i].chapter = Some(*c);
            }
        }
    }
    // 第一项之前的内容（封面、书名页）：补一个「前附」单元
    let first_pos = entries.iter().map(|e| e.pos).min().unwrap_or(flat.len());
    let mut order: Vec<(usize, usize, usize)> = entries.iter().enumerate().map(|(u, e)| (e.pos, e.toc_index, u)).collect();
    if first_pos > 0 || entries.is_empty() {
        let index = units.len();
        units.push(Unit { index, kind: if entries.is_empty() { UnitKind::Part } else { UnitKind::Matter }, label: if entries.is_empty() { "全文".into() } else { "前附".into() }, key: String::new(), depth: 1, parent: None, book: None, chapter: None });
        order.push((0, 0, index));
        title_page.push(false);
    }
    order.sort();
    // 每一块归哪个单元：起点不晚于它的最后一个（同一处起的，目录里靠后、更深的那个）
    let owner_of = |pos: usize| -> usize {
        let i = order.partition_point(|(p, _, _)| *p <= pos);
        order[i.saturating_sub(1)].2
    };
    let default_numbering = {
        let glasgow = units.iter().any(|u| u.kind == UnitKind::Chapter && u.book.is_some());
        if glasgow { Numbering::Glasgow } else { Numbering::Chapter }
    };
    let numbering = numbering.unwrap_or(default_numbering);
    // 编段落号的单元：章里的节记到章上
    let numbering_unit = |u: usize| -> usize {
        if units[u].kind == UnitKind::Section {
            return ancestors(&units, u).find(|a| units[*a].kind == UnitKind::Chapter).unwrap_or(u);
        }
        u
    };
    let targets = epub::note_targets(book);
    let target_blocks: std::collections::HashSet<usize> = {
        let mut s = std::collections::HashSet::new();
        for (file, id) in targets.keys() {
            if let (Some(doc), Some(start)) = (book.docs.iter().find(|d| &d.file == file), doc_start.get(file.as_str()))
                && let Some(b) = epub::block_with_id(doc, id)
            {
                s.insert(start + b);
            }
        }
        s
    };

    let mut paragraphs: Vec<Paragraph> = Vec::new();
    let mut page: Option<String> = None;
    // 离上一个页码标记多远了（见 STALE_PAGE）
    let mut since_mark: usize = 0;
    // 每个编号单元（章）里的状态：正文数到几、上一段正文、见过的注释标记
    #[derive(Default)]
    struct Numbered {
        body: u32,
        last_body: Option<usize>,
        markers_seen: Vec<String>,
    }
    // 每个目录单元里的状态：有没有正文了（认标题用）、进没进注释区
    #[derive(Default)]
    struct Owned {
        has_body: bool,
        in_notes: bool,
    }
    let mut numbered: HashMap<usize, Numbered> = HashMap::new();
    let mut owned: HashMap<usize, Owned> = HashMap::new();
    for (pos, block) in flat.iter().enumerate() {
        let owner = owner_of(pos);
        let marks: Vec<(usize, String)> = {
            let mut m = block.pages.clone();
            m.sort_by_key(|(at, _)| *at);
            m
        };
        let text_len = block.text.chars().count();
        if block.text.trim().is_empty() {
            if let Some((_, p)) = marks.last() {
                page = Some(p.clone());
                since_mark = 0;
            }
            continue;
        }
        if since_mark > STALE_PAGE {
            page = None;
        }
        let start_page = marks.iter().rfind(|(at, _)| *at == 0).map(|(_, p)| p.clone()).or_else(|| page.clone());
        let breaks: Vec<PageBreak> = marks.iter().filter(|(at, _)| *at > 0 && *at < text_len).map(|(at, p)| PageBreak { at: *at, page: p.clone() }).collect();
        if let Some((at, p)) = marks.last() {
            page = Some(p.clone());
            since_mark = page_weight(&block.text.chars().skip(*at).collect::<String>());
        } else {
            since_mark += page_weight(&block.text);
        }
        let nu = numbering_unit(owner);
        let kind = units[owner].kind;
        let st = numbered.entry(nu).or_default();
        let ow = owned.entry(owner).or_default();
        let label_folded: String = units[owner].label.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
        let text_folded: String = block.text.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
        // 篇名单元开头不成句的短行是篇的标题（「BOOK IV」下面那行篇名是普通的 <p>）
        let book_title = kind == UnitKind::Book && !ends_sentence(&block.text);
        let headingish = block.tag.starts_with('h') && block.tag.len() == 2
            || (block.tag != "table" && !ow.has_body && text_len <= 120 && (block.emphatic || book_title || (!label_folded.is_empty() && (label_folded.contains(&text_folded) || (text_folded.starts_with(&label_folded) && text_folded.chars().count() <= label_folded.chars().count() + 8)))));
        let semantics = |w: &str| block.semantics.iter().any(|s| s == w || s == &format!("doc-{w}"));
        // 注释开头的标记：文字里的「［1］」，或者开头那个回到正文的链接（它被当成引用标记拿掉了）
        let leading_marker = leading_note_marker(&block.text).or_else(|| block.noterefs.first().filter(|r| r.at == 0).map(|r| r.marker.clone()));
        let role = match kind {
            UnitKind::Matter => Role::Matter,
            _ if title_page[owner] => Role::Matter,
            UnitKind::Guide => {
                if headingish {
                    Role::Heading
                } else {
                    Role::Guide
                }
            }
            UnitKind::Notes => {
                if headingish {
                    Role::Heading
                } else {
                    Role::Note
                }
            }
            _ => {
                let semantic_note = ["footnote", "endnote", "footnotes", "endnotes", "rearnote", "rearnotes"].iter().any(|w| semantics(w));
                if ow.in_notes || semantic_note {
                    Role::Note
                } else if headingish {
                    Role::Heading
                } else if leading_marker.as_ref().is_some_and(|m| target_blocks.contains(&pos) || st.markers_seen.contains(m)) {
                    ow.in_notes = true;
                    Role::Note
                } else if semantics("marginalia") || semantics("sidebar") || (block.tag == "aside" && !semantics("footnote")) || ((block.tag == "blockquote" || block.ancestors.iter().any(|a| a == "blockquote")) && text_len <= 160) {
                    Role::Sidenote
                } else {
                    Role::Body
                }
            }
        };
        let seq = paragraphs.len();
        let mut number = None;
        let mut attached = None;
        let mut marker = if role == Role::Note { leading_marker.clone() } else { None };
        match role {
            Role::Body => {
                st.body += 1;
                ow.has_body = true;
                number = Some(st.body);
                st.last_body = Some(seq);
                for r in &block.noterefs {
                    st.markers_seen.push(r.marker.clone());
                }
            }
            Role::Sidenote => attached = st.last_body,
            Role::Note => {
                // 先找带同一个引用标记的正文段
                // 没有标记的接着上一条注释（「译者按」）
                let m = marker.clone().or_else(|| paragraphs.iter().rev().take_while(|p: &&Paragraph| p.unit == nu && p.role == Role::Note).find_map(|p| p.marker.clone()));
                marker = m.clone();
                attached = m.as_ref().and_then(|m| paragraphs.iter().rev().filter(|p| p.unit == nu && p.role == Role::Body).find(|p| p.noterefs.iter().any(|(_, x)| x == m)).map(|p| p.seq)).or(st.last_body);
            }
            _ => {}
        }
        paragraphs.push(Paragraph {
            seq,
            unit: if matches!(role, Role::Guide | Role::Matter) || matches!(kind, UnitKind::Guide | UnitKind::Notes | UnitKind::Matter) { owner } else { nu },
            role,
            number,
            key: String::new(),
            attached,
            text: block.text.clone(),
            page: start_page,
            breaks,
            marker,
            noterefs: block.noterefs.iter().map(|r| (r.at, r.marker.clone())).collect(),
        });
    }
    let has_pages = paragraphs.iter().any(|p| p.page.is_some());
    let language = normalize_language(&book.language, &paragraphs);
    let mut text = Text {
        title: book.title.clone(),
        language,
        creators: book.creators.clone(),
        publisher: book.publisher.clone(),
        date: book.date.clone(),
        identifiers: book.identifiers.clone(),
        format: "epub".into(),
        parser: PARSER_VERSION.into(),
        numbering: Some(numbering),
        page_source: if has_pages { book.page_source.clone() } else { "none".into() },
        units,
        paragraphs,
        warnings,
    };
    text.renumber(numbering);
    text
}

pub(super) fn leading_note_marker(text: &str) -> Option<String> {
    let t = text.trim_start();
    let first: String = t.chars().take(8).collect();
    // 只认方括号：「（1）熟练程度的提高」是列举，不是注释
    let close = first.find(['］', ']', '〕'])?;
    let head = &first[..close + first[close..].chars().next()?.len_utf8()];
    if !head.starts_with(['［', '[', '〔']) {
        return None;
    }
    epub::note_marker(head)
}

fn ancestors(units: &[Unit], i: usize) -> impl Iterator<Item = usize> + '_ {
    std::iter::successors(units[i].parent, move |p| units[*p].parent)
}

fn normalize_language(declared: &str, paragraphs: &[Paragraph]) -> String {
    let d = declared.trim().to_ascii_lowercase();
    let d = d.split(['-', '_']).next().unwrap_or("");
    match d {
        "zh" | "chi" | "zho" => return "zh".into(),
        "en" | "eng" => return "en".into(),
        "" | "und" => {}
        other => return other.to_string(),
    }
    let (mut cjk, mut all) = (0usize, 0usize);
    for p in paragraphs.iter().filter(|p| p.role == Role::Body).take(50) {
        for c in p.text.chars().filter(|c| c.is_alphabetic()) {
            all += 1;
            if is_cjk(c) {
                cjk += 1;
            }
        }
    }
    if all > 0 && cjk * 3 > all { "zh".into() } else { "en".into() }
}
