//! 正文里的注码决定注内引文的位置（注码照它们在正文里的先后，和宏按字符位置排是一回事）；没有注码的注排在最后。

use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum NoteKind {
    Footnote,
    Endnote,
}

impl NoteKind {
    pub const ALL: [Self; 2] = [Self::Footnote, Self::Endnote];

    pub fn part(self) -> &'static str {
        match self {
            Self::Footnote => "word/footnotes.xml",
            Self::Endnote => "word/endnotes.xml",
        }
    }

    pub fn element(self) -> &'static str {
        match self {
            Self::Footnote => "footnote",
            Self::Endnote => "endnote",
        }
    }

    pub fn reference(local: &str) -> Option<Self> {
        match local {
            "footnoteReference" => Some(Self::Footnote),
            "endnoteReference" => Some(Self::Endnote),
            _ => None,
        }
    }
}

pub(crate) type NoteKey = (NoteKind, i64);

pub(crate) enum Event<T> {
    Item(T),
    Reference(NoteKey),
}

/// 每条注只排一次。无正文注码的注按脚注、尾注及其 ID 排在最后。
pub(crate) fn reading_order<T>(body: Vec<Event<T>>, mut notes: BTreeMap<NoteKey, Vec<T>>) -> (Vec<T>, Vec<NoteKey>) {
    let mut items = Vec::new();
    for event in body {
        match event {
            Event::Item(item) => items.push(item),
            Event::Reference(key) => items.extend(notes.remove(&key).unwrap_or_default()),
        }
    }
    let mut orphaned = Vec::new();
    for (key, note) in notes {
        if !note.is_empty() {
            orphaned.push(key);
            items.extend(note);
        }
    }
    (items, orphaned)
}
