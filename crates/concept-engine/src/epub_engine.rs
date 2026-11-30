//! EPUB 交给 engine-txt 读（1.3.0 第 4 期，Pith `decisions/0044`）：引擎读出的单元一个对一个拼回 `epub::Book`
//! （块、id、注释引用、段内分页、HTML 线索，位置从字节换成字），目录项指回引擎对好的那一个单元。
//! 哪一块是正文、旁注、注释，段落号怎么编，照旧在 `text`。

use engine_txt::{Document, Loc};

use crate::epub::{Block, Book, Doc, NoteRef, TocEntry};

/// 读一本 EPUB（压缩包的字节）
pub fn read(bytes: &[u8]) -> Result<Book, String> {
    let doc = engine_txt::from_bytes(bytes, Some("book.epub"), &engine_txt::Options::default()).map_err(|e| match e {
        engine_txt::Error::Damaged | engine_txt::Error::NotText => "这不是一个能打开的 EPUB（文件坏了，或者不是压缩包）。".to_string(),
        other => other.to_string(),
    })?;
    if doc.format != engine_txt::Format::Epub {
        return Err("这不是 EPUB。".into());
    }
    Ok(from_document(&doc))
}

fn chars_at(text: &str, byte: usize) -> usize {
    let mut b = byte.min(text.len());
    while b > 0 && !text.is_char_boundary(b) {
        b -= 1;
    }
    text[..b].chars().count()
}

/// 目录项的 #片段：落在引擎对好的那一块上（它不一定有 id，这里补一个只给目录用的）
fn toc_id(k: usize) -> String {
    format!("\u{1}toc-{k}")
}

pub fn from_document(doc: &Document) -> Book {
    let m = &doc.meta;
    let mut docs: Vec<Doc> = Vec::new();
    // 每个单元在哪一份正文、第几块
    let mut at: Vec<Option<(usize, usize)>> = Vec::with_capacity(doc.units.len());
    for u in &doc.units {
        let Loc::Epub { file, .. } = &u.loc else {
            at.push(None);
            continue;
        };
        if docs.last().is_none_or(|d| &d.file != file) {
            docs.push(Doc { file: file.clone(), blocks: Vec::new(), loose_ids: Vec::new() });
        }
        let n = docs.len() - 1;
        let d = &mut docs[n];
        at.push(Some((n, d.blocks.len())));
        let t = &u.text;
        let html = u.html.clone().unwrap_or_default();
        d.blocks.push(Block {
            tag: html.tag,
            ancestors: html.ancestors,
            semantics: html.semantics,
            text: t.clone(),
            ids: u.ids.iter().map(|a| (a.id.clone(), chars_at(t, a.at))).collect(),
            noterefs: u
                .noterefs
                .iter()
                .map(|n| NoteRef { at: chars_at(t, n.at), marker: n.marker.clone(), target: n.target.split_once('#').map(|(f, id)| (f.to_string(), id.to_string())) })
                .collect(),
            pages: u.breaks.iter().map(|b| (chars_at(t, b.at), b.page.clone())).collect(),
            emphatic: html.emphatic,
        });
    }
    // 目录：引擎的目录项（先序）指回它对好的单元；同一单元上的几项（篇、章指同一处）也一样
    let mut flat = Vec::new();
    fn walk<'a>(items: &'a [engine_txt::OutlineItem], out: &mut Vec<&'a engine_txt::OutlineItem>) {
        for it in items {
            out.push(it);
            walk(&it.children, out);
        }
    }
    walk(&doc.outline, &mut flat);
    let same_place = |a: &Loc, b: &Loc| match (a, b) {
        (Loc::Epub { spine: s1, file: f1, paragraph: p1, page: g1, .. }, Loc::Epub { spine: s2, file: f2, paragraph: p2, page: g2, .. }) => s1 == s2 && f1 == f2 && p1 == p2 && g1 == g2,
        _ => false,
    };
    let mut toc = Vec::new();
    let mut last = 0;
    for (k, o) in flat.iter().enumerate() {
        // 先找一模一样的（章名也一样），再找同一处（几项指同一个单元时，外层的章名和单元记的不同），从上一项往后找
        let exact = doc.units.iter().position(|u| u.loc == o.loc);
        let near = || doc.units.iter().enumerate().skip(last).find(|(_, u)| same_place(&u.loc, &o.loc)).map(|(i, _)| i).or_else(|| doc.units.iter().position(|u| same_place(&u.loc, &o.loc)));
        let Some(i) = exact.or_else(near) else { continue };
        let Some((d, b)) = at[i] else { continue };
        last = i;
        let id = toc_id(k);
        docs[d].blocks[b].ids.insert(0, (id.clone(), 0));
        toc.push(TocEntry { label: o.title.clone(), file: docs[d].file.clone(), fragment: Some(id), depth: o.level as u32 });
    }
    let page_source = match m.page_source {
        Some(engine_txt::PageSource::Nav) => "page-list",
        Some(engine_txt::PageSource::PageMap) => "page-map",
        Some(engine_txt::PageSource::Ncx) => "ncx-pagelist",
        Some(engine_txt::PageSource::Anchors) => "anchors",
        _ => "none",
    };
    Book {
        title: m.title.clone().unwrap_or_default(),
        language: m.language.clone().unwrap_or_default(),
        creators: m.creators.clone(),
        publisher: m.publisher.clone().unwrap_or_default(),
        date: m.date.clone().unwrap_or_default(),
        identifiers: m.identifiers.clone(),
        toc,
        docs,
        page_source: page_source.into(),
        warnings: m.warnings.clone(),
    }
}

#[cfg(test)]
mod tests {
    use crate::fixture::{Flavor, chinese_epub, english_epub};

    /// 三份夹具读出来：目录项都指回了块，块和注释都在（逐段和旧读法一样，换的时候对过，`decisions/0044`）
    #[test]
    fn fixtures_read_into_books() {
        for bytes in [english_epub(Flavor::Epub3), english_epub(Flavor::Epub2Split), chinese_epub()] {
            let book = super::read(&bytes).unwrap();
            assert!(!book.docs.is_empty() && !book.toc.is_empty());
            for e in &book.toc {
                let doc = book.docs.iter().find(|d| d.file == e.file).expect("目录项的正文在");
                assert!(crate::epub::block_with_id(doc, e.fragment.as_deref().unwrap()).is_some(), "目录项「{}」指回了块", e.label);
            }
        }
        assert!(super::read(b"not a zip").is_err());
    }
}
