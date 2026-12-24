//! 引用键（`[@key]`、`\cite{key}` 里的那个）：库里写明的用写明的，没有的现算，不写回库。
//! 现算的是「第一作者的姓 + 年」全小写 ASCII，重名按条目编号加 a、b…；回收站里的也占位，移进移出别人的键不变。

use std::collections::{HashMap, HashSet};

use pinyin::ToPinyin;
use rusqlite::Connection;
use unicode_normalization::UnicodeNormalization;

use crate::common::err;
use crate::text::is_han;

/// 作姓时读音和常用音不同的
const SURNAMES: &[(char, &str)] = &[
    ('单', "shan"), ('單', "shan"), ('曾', "zeng"), ('解', "xie"), ('仇', "qiu"), ('查', "zha"), ('区', "ou"), ('區', "ou"), ('任', "ren"),
    ('朴', "piao"), ('盖', "ge"), ('蓋', "ge"), ('尉', "wei"), ('翟', "zhai"), ('冼', "xian"), ('洗', "xian"), ('华', "hua"), ('覃', "qin"),
    ('缪', "miao"), ('繆', "miao"), ('乐', "yue"), ('樂', "yue"), ('员', "yun"), ('員', "yun"), ('召', "shao"), ('折', "she"), ('祭', "zhai"),
    ('那', "na"), ('黑', "he"), ('秘', "bi"), ('逄', "pang"), ('隗', "wei"), ('燕', "yan"), ('宁', "ning"), ('种', "chong"), ('纪', "ji"),
    ('么', "yao"), ('卜', "bu"), ('晁', "chao"), ('郇', "xun"), ('郗', "xi"), ('乜', "nie"), ('葛', "ge"), ('令', "ling"), ('哈', "ha"),
];

/// 复姓（含读音特别的整个写出来）
const COMPOUND: &[(&str, &str)] = &[
    ("尉迟", "yuchi"), ("尉遲", "yuchi"), ("万俟", "moqi"), ("萬俟", "moqi"), ("澹台", "tantai"), ("澹臺", "tantai"), ("长孙", "zhangsun"),
    ("長孫", "zhangsun"), ("单于", "chanyu"), ("鲜于", "xianyu"), ("鮮于", "xianyu"), ("欧阳", "ouyang"), ("歐陽", "ouyang"),
    ("司马", "sima"), ("司馬", "sima"), ("诸葛", "zhuge"), ("諸葛", "zhuge"), ("上官", "shangguan"), ("夏侯", "xiahou"), ("皇甫", "huangfu"),
    ("公孙", "gongsun"), ("公孫", "gongsun"), ("慕容", "murong"), ("令狐", "linghu"), ("司徒", "situ"), ("司空", "sikong"),
    ("端木", "duanmu"), ("东方", "dongfang"), ("東方", "dongfang"), ("独孤", "dugu"), ("獨孤", "dugu"), ("南宫", "nangong"), ("南宮", "nangong"),
    ("呼延", "huyan"), ("宇文", "yuwen"), ("轩辕", "xuanyuan"), ("軒轅", "xuanyuan"), ("闻人", "wenren"), ("聞人", "wenren"),
    ("钟离", "zhongli"), ("鍾離", "zhongli"), ("申屠", "shentu"), ("太史", "taishi"), ("西门", "ximen"), ("西門", "ximen"),
    ("濮阳", "puyang"), ("濮陽", "puyang"), ("淳于", "chunyu"), ("赫连", "helian"), ("赫連", "helian"), ("拓跋", "tuoba"),
];

/// 三四个字也不是人名的结尾
const BODIES: &[&str] = &[
    "部", "局", "厅", "廳", "署", "院", "委", "大学", "大學", "学会", "學會", "协会", "協會", "公司", "中心", "集团", "集團", "银行", "銀行",
    "杂志", "日报", "時報", "时报", "政府", "小组", "办公室",
];

/// 题名开头不算实词的（照 Zotero 的停用词）
const STOP: &[&str] = &[
    "a", "an", "the", "on", "in", "of", "at", "to", "for", "and", "some", "from", "do", "does", "is", "are", "what", "why", "how", "by", "with",
    "el", "la", "las", "los", "il", "lo", "le", "les", "l", "un", "una", "une", "uno", "der", "die", "das", "dem", "den", "ein", "eine", "des", "du", "de",
];

/// 一条文献的键从哪来
struct Row {
    id: i64,
    trashed: bool,
    /// 库里写明的（`citationKey` 字段，或「额外」里的 `Citation Key: …` 行），原样
    explicit: Option<String>,
    key: String,
}

/// 整个库的键：一次算齐，逐条不再查库
pub struct Keys {
    rows: Vec<Row>,
    index: HashMap<i64, usize>,
}

impl Keys {
    pub fn load(c: &Connection) -> Result<Keys, String> {
        let authors = first_authors(c)?;
        let explicit_field: HashMap<i64, String> = c
            .prepare("SELECT item_id, value FROM item_fields WHERE field = 'citationKey'")
            .and_then(|mut s| s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
            .map_err(err)?;
        let mut st = c.prepare("SELECT id, title, year, extra, deleted_at IS NOT NULL FROM items ORDER BY id").map_err(err)?;
        let mut found = st.query([]).map_err(err)?;
        let mut rows = Vec::new();
        let mut bases = Vec::new();
        while let Some(r) = found.next().map_err(err)? {
            let id: i64 = r.get(0).map_err(err)?;
            let title: Option<String> = r.get(1).map_err(err)?;
            let year: Option<i64> = r.get(2).map_err(err)?;
            let extra: Option<String> = r.get(3).map_err(err)?;
            let explicit = explicit_field.get(&id).map(|k| k.trim().to_string()).or_else(|| extra.as_deref().and_then(extra_key));
            let explicit = explicit.filter(|k| !safe(k).is_empty());
            bases.push(if explicit.is_some() { String::new() } else { computed(authors.get(&id), title.as_deref(), year) });
            rows.push(Row { id, trashed: r.get(4).map_err(err)?, explicit, key: String::new() });
        }
        // BibTeX 的键不分大小写，占用也这样比。写明的先占，现算的让开
        let mut taken = HashSet::new();
        let mut next: HashMap<String, usize> = HashMap::new();
        for row in &mut rows {
            if let Some(k) = &row.explicit {
                row.key = claim(&safe(k), &mut taken, &mut next);
            }
        }
        for (row, base) in rows.iter_mut().zip(&bases) {
            if row.explicit.is_none() {
                row.key = claim(base, &mut taken, &mut next);
            }
        }
        let index = rows.iter().enumerate().map(|(i, r)| (r.id, i)).collect();
        Ok(Keys { rows, index })
    }

    pub fn get(&self, id: i64) -> Option<&str> {
        self.index.get(&id).map(|i| self.rows[*i].key.as_str())
    }

    /// 报告里写的一个键可能指哪几条：先写明的，再现算的；同一档里没进回收站的在前。
    pub fn find(&self, key: &str) -> Vec<i64> {
        let mut out: Vec<(u8, bool, i64)> = Vec::new();
        for r in &self.rows {
            let rank = match &r.explicit {
                Some(k) if k == key => 0,
                _ if r.key == key => if r.explicit.is_some() { 0 } else { 1 },
                Some(k) if k.eq_ignore_ascii_case(key) => 2,
                _ if r.key.eq_ignore_ascii_case(key) => 3,
                _ => continue,
            };
            out.push((rank, r.trashed, r.id));
        }
        out.sort_unstable();
        out.into_iter().map(|(_, _, id)| id).collect()
    }
}

/// 占一个键：没人用就原样，有人用依次加 a…z、aa…
fn claim(base: &str, taken: &mut HashSet<String>, next: &mut HashMap<String, usize>) -> String {
    let lower = base.to_lowercase();
    let n = next.entry(lower.clone()).or_insert(0);
    loop {
        let suffix = letters(*n);
        *n += 1;
        if taken.insert(format!("{lower}{suffix}")) {
            return format!("{base}{suffix}");
        }
    }
}

/// 0 → 空，1 → a，26 → z，27 → aa
fn letters(mut n: usize) -> String {
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(b'a' + (n % 26) as u8);
        n /= 26;
    }
    out.iter().rev().map(|b| *b as char).collect()
}

/// BibTeX 的语法字符，和 `[@key]` 里分隔用的
pub fn unsafe_char(c: char) -> bool {
    c.is_whitespace() || c.is_control() || matches!(c, '"' | '#' | '%' | '\'' | '(' | ')' | ',' | '=' | '{' | '}' | '~' | '\\' | '@' | ';' | '[' | ']')
}

fn safe(key: &str) -> String {
    key.chars().filter(|c| !unsafe_char(*c)).collect()
}

/// 「额外」里的 `Citation Key: smith2020`
pub fn extra_key(extra: &str) -> Option<String> {
    extra.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        (k.trim().eq_ignore_ascii_case("citation key") && !v.trim().is_empty()).then(|| v.trim().to_string())
    })
}

struct Name {
    family: Option<String>,
    literal: Option<String>,
}

fn first_authors(c: &Connection) -> Result<HashMap<i64, Name>, String> {
    let mut st = c
        .prepare("SELECT cr.item_id, i.item_type, cr.role, cr.family, cr.literal FROM creators cr JOIN items i ON i.id = cr.item_id ORDER BY cr.item_id, cr.position")
        .map_err(err)?;
    let mut rows = st.query([]).map_err(err)?;
    let mut out: HashMap<i64, Name> = HashMap::new();
    while let Some(r) = rows.next().map_err(err)? {
        let id: i64 = r.get(0).map_err(err)?;
        let (ty, role): (String, String) = (r.get(1).map_err(err)?, r.get(2).map_err(err)?);
        if !out.contains_key(&id) && super::is_author(&ty, &role) {
            out.insert(id, Name { family: r.get(3).map_err(err)?, literal: r.get(4).map_err(err)? });
        }
    }
    Ok(out)
}

fn computed(author: Option<&Name>, title: Option<&str>, year: Option<i64>) -> String {
    let name = author
        .and_then(|n| {
            let family = n.family.as_deref().map(str::trim).filter(|s| !s.is_empty());
            family.map(family_word).or_else(|| n.literal.as_deref().map(literal_word))
        })
        .filter(|s| !s.is_empty())
        .or_else(|| title.map(title_word).filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "ref".into());
    format!("{name}{}", year.map_or("nd".into(), |y| y.to_string()))
}

/// 姓那一栏：中文转拼音，西文去掉重音、空格、连字符连成一串（van der Berg → vanderberg）
fn family_word(family: &str) -> String {
    let han = hans(family);
    if han.is_empty() { ascii(family) } else { surname(&han).filter(|(_, n)| *n == han.len()).map_or_else(|| pinyin(&han), |(p, _)| p) }
}

/// 单栏的名字：中文人名取姓，译名（约翰·史密斯）取最后一段，机构取开头
fn literal_word(name: &str) -> String {
    // 「[美] 约翰·史密斯」「张三（Zhang San）」：括号里的不算
    let mut depth = 0i32;
    let plain: String = name
        .chars()
        .filter(|c| match c {
            '[' | '［' | '〔' | '【' | '(' | '（' => { depth += 1; false }
            ']' | '］' | '〕' | '】' | ')' | '）' => { depth = (depth - 1).max(0); false }
            _ => depth == 0,
        })
        .collect();
    let plain = if plain.trim().is_empty() { name } else { plain.as_str() };
    if hans(plain).is_empty() {
        return title_word(plain);
    }
    let segment = plain.rsplit(['·', '•', '・', '‧']).next().unwrap_or(plain);
    let han = hans(segment);
    if segment.len() != plain.len() {
        return if han.is_empty() { ascii(segment) } else { pinyin(&han[..han.len().min(4)]) };
    }
    let text: String = han.iter().collect();
    if (2..=4).contains(&han.len()) && !(han.len() > 2 && BODIES.iter().any(|b| text.ends_with(b))) {
        return surname(&han).map(|(p, _)| p).unwrap_or_default();
    }
    pinyin(&han[..han.len().min(4)])
}

/// 开头的姓：（拼音，占几个字）
fn surname(han: &[char]) -> Option<(String, usize)> {
    if han.len() >= 2 {
        let two: String = han[..2].iter().collect();
        if let Some((_, p)) = COMPOUND.iter().find(|(s, _)| *s == two) {
            return Some((p.to_string(), 2));
        }
    }
    let first = *han.first()?;
    let p = SURNAMES.iter().find(|(c, _)| *c == first).map(|(_, p)| p.to_string()).unwrap_or_else(|| pinyin(&[first]));
    (!p.is_empty()).then_some((p, 1))
}

/// 题名（和西文机构名）的第一个实词；中文题名取头四个字
fn title_word(title: &str) -> String {
    let words: Vec<&str> = title.split(|c: char| !c.is_alphanumeric() && !unicode_normalization::char::is_combining_mark(c)).filter(|w| !w.is_empty()).collect();
    let word = |w: &str| if w.chars().any(is_han) { pinyin(&hans(title)[..hans(title).len().min(4)]) } else { ascii(w) };
    words
        .iter()
        .filter(|w| !STOP.contains(&w.to_lowercase().as_str()))
        .chain(words.iter())
        .map(|w| word(w))
        .find(|w| !w.is_empty())
        .unwrap_or_default()
}

fn hans(s: &str) -> Vec<char> {
    s.chars().filter(|c| is_han(*c)).collect()
}

fn pinyin(han: &[char]) -> String {
    han.iter().filter_map(|c| c.to_pinyin()).map(|p| p.plain().replace('ü', "v")).collect()
}

/// 只留小写 ASCII 字母和数字：重音去掉，拆不开的字母照惯常写法换
fn ascii(s: &str) -> String {
    let mut out = String::new();
    for c in s.nfkd() {
        match c {
            'ß' | 'ẞ' => out.push_str("ss"),
            'æ' | 'Æ' => out.push_str("ae"),
            'œ' | 'Œ' => out.push_str("oe"),
            'ø' | 'Ø' => out.push('o'),
            'ł' | 'Ł' => out.push('l'),
            'đ' | 'Đ' | 'ð' | 'Ð' => out.push('d'),
            'þ' | 'Þ' => out.push_str("th"),
            'ı' => out.push('i'),
            c if c.is_ascii_alphanumeric() => out.push(c.to_ascii_lowercase()),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surnames_and_titles_become_ascii() {
        let family = |f: &str| computed(Some(&Name { family: Some(f.into()), literal: None }), None, Some(2019));
        let literal = |l: &str| computed(Some(&Name { family: None, literal: Some(l.into()) }), None, Some(2019));
        for (name, key) in [
            ("张", "zhang2019"), ("曾", "zeng2019"), ("欧阳", "ouyang2019"), ("吕", "lv2019"), ("Müller", "muller2019"), ("van der Berg", "vanderberg2019"),
            ("O’Neil-Ford", "oneilford2019"), ("Ångström", "angstrom2019"), ("Łuczak", "luczak2019"), ("Groß", "gross2019"),
        ] {
            assert_eq!(family(name), key, "{name}");
        }
        for (name, key) in [
            ("张三", "zhang2019"), ("单田芳", "shan2019"), ("尉迟恭", "yuchi2019"), ("诸葛孔明", "zhuge2019"), ("解缙", "xie2019"), ("仇英", "qiu2019"),
            ("查良镛", "zha2019"), ("区汉宗", "ou2019"), ("任继愈", "ren2019"), ("朴正熙", "piao2019"), ("盖叫天", "ge2019"),
            ("[美] 约翰·史密斯", "shimisi2019"), ("李四（Li Si）", "li2019"), ("国家统计局", "guojiatongji2019"), ("教育部", "jiaoyubu2019"),
            ("The World Bank", "world2019"), ("OECD", "oecd2019"),
        ] {
            assert_eq!(literal(name), key, "{name}");
        }
        assert_eq!(computed(None, Some("《中国流动人口报告》"), None), "zhongguoliudongnd");
        assert_eq!(computed(None, Some("The Art of Sampling"), Some(1999)), "art1999");
        assert_eq!(computed(None, Some("What is the"), Some(1999)), "what1999", "全是停用词就用第一个");
        assert_eq!(computed(None, Some("—"), None), "refnd");
        assert_eq!(computed(None, None, None), "refnd");
    }

    #[test]
    fn suffixes_run_past_z() {
        assert_eq!((letters(0), letters(1), letters(26), letters(27), letters(52), letters(53)),
            ("".into(), "a".into(), "z".into(), "aa".into(), "az".into(), "ba".into()));
    }
}
