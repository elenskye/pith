//! 正文里的注码决定注内引文的位置（注码照它们在正文里的先后，和宏按字符位置排是一回事）；没有注码的注 Word 不显示、存盘时丢掉，里面的引文不编号、不改。

use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum NoteKind {
    Footnote,
    Endnote,
}

impl NoteKind {
    pub const ALL: [Self; 2] = [Self::Footnote, Self::Endnote];

    pub fn name(self) -> &'static str {
        match self {
            Self::Footnote => "脚注",
            Self::Endnote => "尾注",
        }
    }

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

pub(crate) fn duplicate_note_error(kind: NoteKind, id: i64) -> String {
    format!("{}编号 {id} 重复，无法安全更新", kind.name())
}

pub(crate) fn nested_control_error(key: Option<NoteKey>, index: Option<usize>) -> String {
    let story = key.map(|(kind, id)| format!("{} {id} 的", kind.name())).unwrap_or_else(|| "正文的".into());
    let control = index.map(|i| format!("第 {} 处引文控件", i + 1)).unwrap_or_else(|| "书目控件".into());
    format!("{story}{control}包含其他内容控件、注码或文本框，无法安全更新")
}

pub(crate) enum Event<T> {
    Item(T),
    Reference(NoteKey),
}

/// 每条注只排一次。正文里没有注码的注 Word 不显示（打开就丢，存盘时删掉），里面的引文不进顺序，只把注交回去报告。
pub(crate) fn reading_order<T>(body: Vec<Event<T>>, mut notes: BTreeMap<NoteKey, Vec<T>>) -> (Vec<T>, Vec<NoteKey>) {
    let mut items = Vec::new();
    for event in body {
        match event {
            Event::Item(item) => items.push(item),
            Event::Reference(key) => items.extend(notes.remove(&key).unwrap_or_default()),
        }
    }
    let orphaned = notes.into_iter().filter(|(_, note)| !note.is_empty()).map(|(key, _)| key).collect();
    (items, orphaned)
}
