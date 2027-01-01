//! 严格的一遍一条都没找到时，再放宽作者的写法试一次：库里的作者没填全、机构名写法不同、中文作者存成拼音。
//! 题名照样整个对上，年份必须相同，只剩一条才用，用了一律提醒。题名差几个字、第一作者是别人的不放宽。

use super::*;
use crate::bibtex::readings;

impl Library {
    /// 交回用哪一条和怎么对上的；几条都行是 `Err`；一条都没有是 `None`
    pub(super) fn loosely(&self, reference: &Reference, by_key: &[usize], doi: bool) -> Option<Found> {
        let rows = &self.keys.rows;
        let mut fits: Vec<(usize, usize, (usize, usize), String)> = (0..rows.len()).filter_map(|at| {
            let (now, item) = (self.keys.standing(at), &self.items[at]);
            let fair = !rows[now].trashed && item.long && reference.has_year(&rows[now]) && reference.text.contains(&item.norm)
                && !(doi && (rows[at].doi.is_some() || rows[now].doi.is_some())) && !reference.another_kind(&rows[at].item_type);
            if !fair {
                return None;
            }
            let places = reference.places(&item.norm).filter(|(from, to)| reference.ends(*from, *to) && reference.signed(item, (*from, *to)));
            let (place, why) = places.filter_map(|p| Some((p, reference.nearly(p.0, &rows[at])?))).next()?;
            Some((at, now, place, why))
        }).collect();
        let places: Vec<_> = fits.iter().map(|f| f.2).collect();
        fits.retain(|f| !places.iter().any(|(from, to)| *from == f.2.0 && *to > f.2.1));
        let mut seen = HashSet::new();
        fits.retain(|f| seen.insert(f.1));
        match fits.as_slice() {
            [] => None,
            [(at, _, place, why)] => {
                let mut notes = vec![why.clone()];
                notes.extend(reference.trailing(place.1).map(|more| format!("著录的题名后面还有「{more}」，核对一下")));
                notes.extend(doi.then(|| "库里这条没有 DOI".into()));
                Some(Ok(self.used(reference, by_key, *at, "题名", notes)))
            }
            many => Some(Err(self.miss(&many.iter().map(|f| f.1).collect::<Vec<_>>(), format!("库里有 {} 条题名相同、作者写法相近（编号 {}），分不出是哪条。", many.len(),
                many.iter().map(|f| rows[f.1].id.to_string()).collect::<Vec<_>>().join("、"))))),
        }
    }
}

impl Reference {
    /// 题名从第 `from` 个词起，前面的署名放宽了看是不是这一条的：交回怎么对上的
    fn nearly(&self, from: usize, row: &Row) -> Option<String> {
        let rank = row.people.iter().map(|n| n.rank).min()?;
        let leads: Vec<&Name> = row.people.iter().filter(|n| n.rank == rank).collect();
        // 夹着前一篇题名的不看
        if from == 0 || !self.one_part(from) {
            return None;
        }
        if self.renamed(from, &leads) {
            return Some(format!("著录的机构名和库里的「{}」写法不同，核对一下", leads[0].literal.as_deref().unwrap_or_default()));
        }
        if self.spelled(from, &leads) {
            return Some("作者是照拼音对上的，核对一下".into());
        }
        self.longer(from, &leads).then(|| "著录的作者比库里多，核对一下".into())
    }

    /// 库里的作者依次全写着，后面多出来的都像人名
    fn longer(&self, from: usize, leads: &[&Name]) -> bool {
        // 姓后面要跟着名：「Reed, Bob」不能当成「Reed」和另一个人
        let Some(known) = leads.iter().map(|n| whole(n)).collect::<Option<Vec<_>>>().filter(|k| k.len() <= 60) else { return false };
        const AND: &str = "(?:,(?:and )?| and )";
        let Ok(names) = Regex::new(&format!("^{}(?:,(?:and )?| and |[ ,]?[和与與及暨] ?)(?P<more>.+?)(?:[ ,]et al|[ ,]and others|[ ,]?等)?(?:[ ,]?(?:主编|主編|编著|編著|合著|编|編|著)|[ ,]eds?)?(?:[ ,]?#)?$",
            known.join(&format!("(?:{AND}|[ ,]?[和与與及暨] ?)")))) else { return false };
        let byline = self.byline(from);
        let Some(more) = names.captures(&byline).and_then(|m| m.name("more")) else { return false };
        if more.as_str().contains(is_han) {
            return more.as_str().split([',', '和', '与', '與', '及', '暨']).all(|n| han_person(n.trim()));
        }
        // 西文的：姓加首字母、首字母加姓，或者写全的名和姓；词都要大写开头，题名里的词多半不是
        static PEOPLE: LazyLock<Regex> = LazyLock::new(|| {
            const PART: &str = "(?:(?:van|von|der|den|de|del|della|di|da|dos|la|le|ten|ter|el|al|bin) )*";
            let one = format!("(?:{PART}[a-z]{{2,}}(?: [a-z]{{2,}})?[ ,][a-z]{{1,2}}(?: [a-z])*|[a-z](?: [a-z])* {PART}[a-z]{{2,}}(?: [a-z]{{2,}})?|[a-z]{{2,}}(?: [a-z])* {PART}[a-z]{{2,}})(?:[ ,](?:jr|sr|ii|iii))?");
            Regex::new(&format!("^{one}(?:(?:,(?:and )?| and ){one})*$")).unwrap()
        });
        let count = |s: &str| s.split([' ', ',']).filter(|w| !w.is_empty()).count();
        let (skip, take) = (count(&byline[..more.start()]), count(more.as_str()));
        PEOPLE.is_match(more.as_str()) && self.signers(from).skip(skip).take(take).all(|raw| {
            raw.starts_with(char::is_uppercase) || matches!(raw, "and" | "van" | "von" | "der" | "den" | "de" | "del" | "della" | "di" | "da" | "dos" | "la" | "le" | "ten" | "ter" | "el" | "al" | "bin")
        })
    }

    /// `byline` 里的每个词在原文里的样子
    fn signers(&self, from: usize) -> impl Iterator<Item = &str> {
        self.tokens[..from].iter().enumerate().filter(|(at, t)| {
            let word = self.word(*at);
            word != "the" && (!t.aside || word.chars().take_while(char::is_ascii_digit).count() == 4 || matches!(word, "d" | "nd" | "press" | "forthcoming"))
        }).map(|(_, t)| &self.raw[t.raw.clone()])
    }

    /// 两边是同一个机构的两种写法：带不带「中国」、上级单位，全称和英文缩写
    fn renamed(&self, from: usize, leads: &[&Name]) -> bool {
        let [Name { literal: Some(name), family: None, .. }] = leads else { return false };
        let before: Vec<&Token> = self.tokens[..from].iter().filter(|t| !t.aside).collect();
        // 年份写在后面的「World Bank. 2014. 题名」
        let before = match before.split_last() {
            Some((last, rest)) if self.raw[last.raw.clone()].chars().all(|c| c.is_ascii_digit()) => rest,
            _ => &before[..],
        };
        let (Some(first), Some(last)) = (before.first(), before.last()) else { return false };
        let said = &self.raw[first.raw.start..last.raw.end];
        let kept = unbracketed(name);
        let kept: String = if kept.trim().is_empty() { name.chars() } else { kept.chars() }.map(halfwidth).collect();
        if said.contains(is_han) {
            let (said, kept) = (unsigned(said), unsigned(&kept));
            // 著录里要是连着的一个名字；库里的得像机构，不然人名的后几个字也算。
            // 国名只在整个相等时不论：去掉再比后缀，「中国农业大学」就成了「南京农业大学」的后几个字
            return before.len() == 1 && kept.chars().all(is_han) && [&said, &kept].iter().all(|n| body(bare(n)))
                && (bare(&said) == bare(&kept) || [(&said, &kept), (&kept, &said)].iter().any(|(long, short)| short.chars().count() >= 4 && long.ends_with(short.as_str())));
        }
        short_for(said, &kept) || short_for(&kept, said)
    }

    /// 一边是汉字、一边是拼音的同几个人：都从第一作者起、照先后，后面的可以不写全
    fn spelled(&self, from: usize, leads: &[&Name]) -> bool {
        static END: LazyLock<Regex> = LazyLock::new(|| Regex::new("(?:[ ,]et al|[ ,]and others|[ ,]?等)?(?:[ ,]?(?:主编|主編|编著|編著|合著|编|編|著|译|譯)|[ ,]eds?)?(?:[ ,]?#)?$").unwrap());
        let byline = self.byline(from);
        let said = &byline[..END.find(&byline).map_or(byline.len(), |m| m.start())];
        if said.is_empty() {
            return false;
        }
        if said.contains(is_han) {
            let said: Vec<&str> = said.split(',').map(str::trim).collect();
            return said.len() <= leads.len() && said.iter().zip(leads).all(|(han, name)| han_person(han) && latin(name).is_some_and(|ways| {
                readings(han).iter().any(|(family, given)| ways.contains(&(same_u(family), same_u(&given.concat()))))
            }));
        }
        let mut each = leads.iter().map_while(|n| {
            let han = han_name(n)?;
            let ways: Vec<String> = readings(&han).into_iter().map(|(family, given)| {
                let (family, given) = (same_u(&family), same_u(&given.join(" ?")));
                format!("{family}[ ,]{given}|{given}[ ,]{family}")
            }).collect();
            (!ways.is_empty()).then(|| format!("(?:{})", ways.join("|")))
        });
        let Some(first) = each.next() else { return false };
        // 写在前面的省不掉：缺了中间一个，后面的就对不上
        let rest = each.take(60).collect::<Vec<_>>().into_iter().rev().fold(String::new(), |rest, one| format!("(?:(?:,(?:and )?| and ){one}{rest})?"));
        Regex::new(&format!("^{first}{rest}$")).is_ok_and(|names| names.is_match(&same_u(said)))
    }
}

/// 一个人写全了（连名带姓）的样子；库里只有姓的、机构、汉字的照原来的
fn whole(name: &Name) -> Option<String> {
    let form = person(name)?;
    let Some((family, given)) = parts(name) else { return Some(form) };
    let family = family.join(" ");
    if given.is_empty() || family.contains(is_han) {
        return Some(form);
    }
    let given = given_names(&given);
    Some(format!("(?:{family}[ ,]{given}|{given} {family})(?:[ ,](?:jr|sr|ii|iii))?"))
}

/// 常见的姓；多出来的作者照它认，「环境保护」「社会」这种词不算人名
const FAMILIES: &str = "王李张劉刘陈陳杨楊赵趙黄黃周吴吳徐孙孫胡朱高林何郭马馬罗羅梁宋郑鄭谢謝韩韓唐冯馮于董萧蕭程曹袁邓鄧许許傅沈曾彭吕呂苏蘇卢盧蒋蔣蔡贾賈丁魏薛叶葉阎閻余潘杜戴夏钟鍾汪田任姜范方石姚谭譚廖邹鄒熊金陆陸郝孔白崔康毛邱秦江史顾顧侯邵孟龙龍万萬段雷钱錢汤湯尹黎易常武乔喬贺賀赖賴龚龔文庞龐樊兰蘭殷施陶洪翟安颜顏倪严嚴牛温溫芦蘆季俞章鲁魯葛伍韦韋申尤毕畢聂聶丛叢焦向柳邢路岳齐齊梅莫庄莊辛管祝左涂谷祁时時舒耿牟卜詹关關苗凌费費纪紀靳盛童欧歐甄项項曲游阳陽裴席卫衛查屈鲍鮑覃霍翁隋甘景薄单單包司柏宁寧柯阮桂闵閔解强強柴华華车車冉房边邊仇朴盖蓋";

/// 像一个中文人名：两三个字、姓常见，或者复姓
fn han_person(name: &str) -> bool {
    let chars: Vec<char> = name.chars().collect();
    let compound = chars.len() >= 3 && readings(name).first().is_some_and(|(_, given)| given.len() + 2 == chars.len());
    chars.iter().all(|c| is_han(*c)) && !body(name) && if compound { chars.len() <= 4 } else { (2..=3).contains(&chars.len()) && FAMILIES.contains(chars[0]) }
}

/// 中文人名连成一串
fn han_name(name: &Name) -> Option<String> {
    let text = match (&name.family, &name.given, &name.literal) {
        (Some(family), given, _) => format!("{family}{}", given.as_deref().unwrap_or_default()),
        (None, _, Some(literal)) => unbracketed(literal),
        _ => return None,
    };
    let text: String = text.split_whitespace().collect();
    ((2..=4).contains(&text.chars().count()) && text.chars().all(is_han) && !body(&text)).then_some(text)
}

/// 拼音写的人名：（姓，名）的几种可能，名连成一串。哪一栏是姓不一定，先后两种都算
fn latin(name: &Name) -> Option<Vec<(String, String)>> {
    let column = |s: &Option<String>| s.as_deref().map(words).unwrap_or_default();
    let (family, given) = (column(&name.family), column(&name.given));
    let all: Vec<String> = if family.is_empty() { words(&unbracketed(name.literal.as_deref()?)) } else { family.iter().chain(&given).cloned().collect() };
    if all.len() < 2 || all.iter().any(|w| !w.chars().all(|c| c.is_ascii_lowercase())) {
        return None;
    }
    let pair = |a: &[String], b: &[String]| (same_u(&a.concat()), same_u(&b.concat()));
    let cuts = if family.is_empty() || given.is_empty() { vec![1, all.len() - 1] } else { vec![family.len()] };
    Some(cuts.into_iter().flat_map(|at| { let (a, b) = all.split_at(at); [pair(a, b), pair(b, a)] }).collect())
}

/// 「吕」有 lv、lu、lyu 几种拼法，都写成 lu
fn same_u(pinyin: &str) -> String {
    pinyin.replace("lyu", "lu").replace("nyu", "nu").replace("lv", "lu").replace("nv", "nu")
}

/// 去掉「编」这类字的机构名
fn unsigned(name: &str) -> String {
    let name: String = name.split_whitespace().collect();
    ["主编", "主編", "编著", "編著", "编", "編", "著"].iter().find_map(|w| name.strip_suffix(w)).unwrap_or(&name).into()
}

/// 再去掉国名
fn bare(name: &str) -> &str {
    ["中华人民共和国", "中華人民共和國", "中国", "中國"].iter().find_map(|w| name.strip_prefix(w)).filter(|rest| rest.chars().count() >= 3).unwrap_or(name)
}

/// 像机构名
fn body(name: &str) -> bool {
    const ENDS: [&str; 21] = ["部", "局", "厅", "廳", "署", "院", "委", "会", "會", "司", "处", "處", "办", "所", "社", "行", "中心", "大学", "大學", "政府", "集团"];
    crate::import::complete::org_like(name) || (name.chars().count() >= 3 && ENDS.iter().any(|e| name.ends_with(e)))
}

/// 西文的像机构名：人名里不会有的词
fn western_body(name: &str) -> bool {
    const WORDS: [&str; 33] = ["of", "for", "and", "the", "world", "international", "national", "united", "nations", "european", "american", "african", "asian", "bank", "fund", "union", "board",
        "trust", "service", "services", "system", "authority", "administration", "federation", "alliance", "league", "network", "forum", "programme", "program", "project", "survey", "statistics"];
    crate::import::complete::org_like(name) || name.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| WORDS.contains(&w))
}

/// `short` 是机构名 `long` 的首字母缩写（全大写、至少三个字母）；连字符连着的词可以只算一个字母
fn short_for(short: &str, long: &str) -> bool {
    let short = short.trim();
    if short.len() < 3 || !short.chars().all(|c| c.is_ascii_uppercase()) || !western_body(long) {
        return false;
    }
    let initials = |cut: fn(char) -> bool| {
        let small = ["of", "the", "and", "for", "on", "in", "to", "a", "at", "by"];
        long.split(cut).map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).filter(|w| !w.is_empty() && !small.contains(&w.to_lowercase().as_str()))
            .filter_map(|w| ascii(w).chars().next()).collect::<String>().to_uppercase()
    };
    initials(|c| c.is_whitespace()) == short || initials(|c| c.is_whitespace() || c == '-') == short
}
