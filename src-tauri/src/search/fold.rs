//! 搜索只拿来比的写法：繁体、异体折成一个简体字，西文去重音，Müller、Mueller、Muller 互通。
//! 入索引、查询、在原文里找命中处都走这里；显示的字永远是原样的。
//!
//! 简繁和重音的底子是 `engine_core::find::normalize`（PDF 里的查找也用它），这里补两样：它一繁只对一简，
//! 对得上几个简体的并成一个（`same_word`，宁可多搜到）；德语、北欧字母的两种转写（`long`、`short`）。

use std::sync::LazyLock;

use engine_core::find::normalize;

use super::{is_cjk, is_word_char};
use crate::text::halfwidth;

/// 猜出来的写法（Mueller → muller）在索引里带的记号：只有整个词一样才算，不让「pot」按前缀搜到「Poetry」
pub(super) const GUESS: char = '\u{E0AE}';

/// 照「ue 是 ü」猜会撞上别的常用词的英文词
const NOT_GERMAN: [&str; 12] = ["guest", "guests", "guess", "poets", "poems", "poesy", "aerial", "aeries", "aeration", "daemon", "loess", "stoep"];

/// 引擎的表里没有的异体，和一繁对几简时引擎没选的那个
fn same_word(c: char) -> char {
    match c {
        '著' => '着',
        '妳' => '你',
        '牠' | '祂' => '它',
        '甚' => '什',
        '画' => '划',
        '瞭' => '了',
        '藉' => '借',
        '覆' => '复',
        '彷' | '倣' => '仿',
        '祇' | '衹' => '只',
        '牴' => '抵',
        '馀' => '余',
        '锺' => '钟',
        '炼' => '链',
        '缐' => '线',
        '讬' => '托',
        '谘' => '咨',
        '阪' => '坂',
        '衞' => '卫',
        '鬪' => '斗',
        '淸' => '清',
        '姪' => '侄',
        '汚' => '污',
        '幷' => '并',
        '麹' => '曲',
        '遶' => '绕',
        '傚' | '効' => '效',
        '粧' => '妆',
        '徧' => '遍',
        '韮' => '韭',
        c => c,
    }
}

/// 常用汉字、扩展 A 和兼容汉字：一次折好一张表
const BLOCKS: [(u32, u32); 2] = [(0x3400, 0x9FFF), (0xF900, 0xFAFF)];
static HAN: LazyLock<[Vec<char>; 2]> = LazyLock::new(|| {
    BLOCKS.map(|(from, to)| {
        let all: String = (from..=to).filter_map(char::from_u32).collect();
        let folded: Vec<char> = normalize(&all).text.chars().collect();
        let table = if folded.len() == (to - from + 1) as usize { folded } else { all.chars().map(one).collect() };
        table.into_iter().map(same_word).collect()
    })
});

fn one(c: char) -> char {
    let n = normalize(c.encode_utf8(&mut [0; 4])).text;
    let mut it = n.chars();
    match (it.next(), it.next()) {
        (Some(x), None) => x,
        _ => c,
    }
}

/// 一个中日韩文字折成的字（一对一）
pub(super) fn han(c: char) -> char {
    let u = c as u32;
    for (i, (from, to)) in BLOCKS.iter().enumerate() {
        if (*from..=*to).contains(&u) {
            return HAN[i][(u - from) as usize];
        }
    }
    if u >= 0x20000 { one(c) } else { c }
}

/// unicode61 当成单独字母、不当重音的，和排版用的连字（PDF 的文字层里常有）
pub(super) fn letters(c: char) -> Option<&'static str> {
    Some(match c {
        'ß' | 'ẞ' => "ss",
        'æ' | 'Æ' => "ae",
        'œ' | 'Œ' => "oe",
        'ø' | 'Ø' => "o",
        'ł' | 'Ł' => "l",
        'đ' | 'Đ' => "d",
        'ı' => "i",
        'ﬀ' => "ff",
        'ﬁ' => "fi",
        'ﬂ' => "fl",
        'ﬃ' => "ffi",
        'ﬄ' => "ffl",
        'ﬅ' | 'ﬆ' => "st",
        _ => return None,
    })
}

fn is_mark(c: char) -> bool {
    matches!(c as u32, 0x300..=0x36F)
}

/// 这个字母转写时后面跟一个 e（ä ö ü ø，含拆开写的）
fn umlaut(c: char, next: Option<char>) -> bool {
    matches!(c, 'ä' | 'ö' | 'ü' | 'Ä' | 'Ö' | 'Ü' | 'ø' | 'Ø') || (matches!(c, 'a' | 'o' | 'u' | 'A' | 'O' | 'U') && next == Some('\u{308}'))
}

/// 折好的一段字，记着每个字来自原文第几个字
pub(crate) struct Folded {
    pub(crate) chars: Vec<char>,
    at: Vec<usize>,
}

impl Folded {
    pub(crate) fn of(text: &[char]) -> Folded {
        Self::with(text, false)
    }

    /// `long`：ü 写成 ue
    fn with(text: &[char], long: bool) -> Folded {
        let mut out = Folded { chars: Vec::with_capacity(text.len()), at: Vec::with_capacity(text.len()) };
        for (i, &raw) in text.iter().enumerate() {
            let c = halfwidth(raw);
            if c.is_ascii() {
                out.push(c.to_ascii_lowercase(), i);
            } else if c.is_whitespace() {
                out.push(' ', i);
            } else if is_cjk(c) {
                out.push(han(c), i);
            } else if is_mark(c) || c == GUESS {
                continue;
            } else if let Some(s) = letters(c) {
                s.chars().for_each(|x| out.push(x, i));
            } else {
                normalize(c.encode_utf8(&mut [0; 4])).text.chars().for_each(|x| out.push(x, i));
            }
            if long && umlaut(c, text.get(i + 1).copied()) {
                out.push('e', i);
            }
        }
        out
    }

    fn push(&mut self, c: char, at: usize) {
        self.chars.push(c);
        self.at.push(at);
    }

    /// 里面的 Mueller 都写成 Muller；没有这样的词是 None
    fn short(&self) -> Option<Folded> {
        let mut drop = Vec::new();
        let mut from = 0;
        while from < self.chars.len() {
            let len = self.chars[from..].iter().take_while(|c| is_word_char(**c)).count();
            drop.extend(spelled_e(&self.chars[from..from + len]).into_iter().map(|i| from + i));
            from += len.max(1);
        }
        if drop.is_empty() {
            return None;
        }
        let keep = |i: &usize| drop.binary_search(i).is_err();
        let kept: Vec<usize> = (0..self.chars.len()).filter(keep).collect();
        Some(Folded { chars: kept.iter().map(|&i| self.chars[i]).collect(), at: kept.iter().map(|&i| self.at[i]).collect() })
    }

    /// 第一处 `word`，原文里的（第几个字, 几个字）
    fn find(&self, word: &[char]) -> Option<(usize, usize)> {
        if word.is_empty() || word.len() > self.chars.len() {
            return None;
        }
        let i = self.chars.windows(word.len()).position(|w| w == word)?;
        Some((self.at[i], self.at[i + word.len() - 1] + 1 - self.at[i]))
    }
}

/// 词里哪几个 e 像是变音的转写（折好的小写）：前面不接元音、q（Bauer、queue），后面跟辅音（Mueller）或 äu（Haeuser），
/// 不是英文词尾的 -es、-ed、-er（values、issued、bluer）
fn spelled_e(w: &[char]) -> Vec<usize> {
    let vowel = |c: char| matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y');
    if w.len() < 5 || NOT_GERMAN.iter().any(|s| s.chars().eq(w.iter().copied())) {
        return Vec::new();
    }
    (1..w.len() - 1)
        .filter(|&i| {
            let (a, next) = (w[i - 1], w[i + 1]);
            w[i] == 'e'
                && matches!(a, 'a' | 'o' | 'u')
                && (i == 1 || !(vowel(w[i - 2]) || w[i - 2] == 'q'))
                && next.is_alphabetic()
                && (!vowel(next) || (a == 'a' && next == 'u'))
                && !(i + 2 == w.len() && matches!(next, 's' | 'd' | 'r'))
        })
        .collect()
}

pub(super) fn base(word: &str) -> String {
    Folded::of(&word.chars().collect::<Vec<_>>()).chars.into_iter().collect()
}

/// Müller → mueller；没有变音字母是 None
pub(super) fn long(word: &str) -> Option<String> {
    let chars: Vec<char> = word.chars().collect();
    let any = chars.iter().enumerate().any(|(i, c)| umlaut(*c, chars.get(i + 1).copied()));
    any.then(|| Folded::with(&chars, true).chars.into_iter().collect())
}

/// Mueller → muller；不像变音转写的是 None
pub(super) fn short(word: &str) -> Option<String> {
    Folded::of(&word.chars().collect::<Vec<_>>()).short().map(|f| f.chars.into_iter().collect())
}

/// 折好的整段字：两段字只比一比时用
pub(crate) fn folded(text: &str) -> String {
    base(text)
}

/// 查询 `q` 里的词在原文里最早的一处：（第几个字, 几个字）。原文一个字可能折成两个（ß），交回的是原文的位置
pub(crate) fn locate(text: &[char], q: &str) -> Option<(usize, usize)> {
    let mut words = Vec::new();
    for w in q.split_whitespace() {
        words.push(base(w));
        words.extend(long(w));
        words.extend(short(w));
    }
    let words: Vec<Vec<char>> = words.iter().map(|w| w.chars().collect()).collect();
    let first = |doc: &Folded| words.iter().filter_map(|w| doc.find(w)).min_by_key(|(i, _)| *i);
    let doc = Folded::of(text);
    // `long`：索引里 Öl 另有 oel 一种写法，按前缀也搜得到（muel → Müller）
    let (at, n) = first(&doc).or_else(|| first(&Folded::with(text, true))).or_else(|| first(&doc.short()?))?;
    // 拆开写的重音跟着它的字母，不从中间切开
    let marks = text[at + n..].iter().take_while(|c| is_mark(**c)).count();
    Some((at, n + marks))
}
