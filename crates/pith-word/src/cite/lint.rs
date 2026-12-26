//! 引文检查（Word 里的 Check）：库里删了的文献、著录会残缺的文献、数据丢了的引文、没有书目、没刷新的。
//! 规则都在这里；宏只把标签和现有文字交来、点了哪条就跳过去。文字给 Word 看，一律英文。
//! 每条文献只列一行，跳到它第一次出现的地方。

use std::collections::BTreeSet;

use serde_json::Value;

use super::plan::{for_render, Issue, Plan};
use super::CiteItemRef;

/// 点了跳到哪里
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    /// 阅读顺序里的第几处引文，从 0 起
    Citation(usize),
    Bibliography,
    /// 没有地方可跳
    Nowhere,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub at: At,
    pub text: String,
}

/// 文档里现在的样子；读不准的（有修订痕迹）是 None，不拿来比
pub struct Shown<'a> {
    /// 每处引文的文字，和 `plan_refresh` 的 `doc` 一一对应
    pub citations: &'a [Option<String>],
    /// 每个书目控件的文字（各段连在一起）
    pub bibliographies: &'a [Option<String>],
}

/// 文献库里有没有
pub struct Shelf<'a> {
    /// 库里有的（含回收站里的）
    pub known: &'a BTreeSet<String>,
    pub trashed: &'a BTreeSet<String>,
}

const TITLE_CHARS: usize = 40;

/// 一个字段：Word 里显示的名字、有其中一个就算有的 CSL 变量
type Need = (&'static str, &'static [&'static str]);

const TITLE: Need = ("title", &["title"]);
const YEAR: Need = ("year", &["issued", "status"]);
const AUTHOR: Need = ("author", &["author"]);

/// 这类文献缺了就著录残缺的字段。本来就常没有的不列（网页的作者和日期、报纸的作者、卷期页码）。
fn needs(kind: &str) -> &'static [Need] {
    const CONTAINER: &[&str] = &["container-title", "container-title-short"];
    match kind {
        "article-journal" => &[AUTHOR, YEAR, TITLE, ("journal", CONTAINER)],
        "article-magazine" => &[YEAR, TITLE, ("magazine", CONTAINER)],
        "article-newspaper" => &[YEAR, TITLE, ("newspaper", CONTAINER)],
        "book" => &[("author", &["author", "editor", "translator", "collection-editor", "container-author"]), YEAR, TITLE, ("publisher", &["publisher"])],
        "chapter" => &[AUTHOR, YEAR, TITLE, ("book title", CONTAINER), ("publisher", &["publisher"])],
        "paper-conference" => &[AUTHOR, YEAR, TITLE, ("proceedings", &["container-title", "container-title-short", "event-title", "event", "collection-title"])],
        "thesis" => &[AUTHOR, YEAR, TITLE, ("university", &["publisher"])],
        "report" => &[("author", &["author", "editor", "publisher", "authority"]), YEAR, TITLE],
        "article" | "speech" | "patent" => &[AUTHOR, YEAR, TITLE],
        "post-weblog" => &[YEAR, TITLE, ("URL", &["URL"])],
        "webpage" => &[TITLE, ("URL", &["URL", "DOI"])],
        // 信件、访谈、图像、手稿这类本来就可以没有题名
        "personal_communication" | "interview" | "graphic" | "map" | "manuscript" | "motion_picture" | "song" | "broadcast" | "post" => &[],
        _ => &[TITLE],
    }
}

fn date_given(v: &Value) -> bool {
    let first = &v["date-parts"][0][0];
    let year = first.as_i64().or_else(|| first.as_str().and_then(|s| s.trim().parse().ok()));
    year.is_some_and(|y| y != 0) || ["literal", "raw"].iter().any(|k| v[*k].as_str().is_some_and(|s| !s.trim().is_empty()))
}

/// 这个变量有值。note 里写成「issued: 2020」的也算（citeproc 认）。
fn given(item: &Value, var: &str) -> bool {
    let v = &item[var];
    let direct = match v {
        Value::String(s) => !s.trim().is_empty(),
        Value::Number(_) => true,
        Value::Array(names) => names.iter().any(|n| ["literal", "family", "given"].iter().any(|k| n[*k].as_str().is_some_and(|s| !s.trim().is_empty()))),
        Value::Object(_) => date_given(v),
        _ => false,
    };
    direct || item["note"].as_str().is_some_and(|n| n.lines().any(|l| l.split_once(':').is_some_and(|(k, v)| k.trim() == var && !v.trim().is_empty())))
}

/// 缺哪些会让著录残缺的字段（英文名）
pub fn missing_fields(item: &Value) -> Vec<&'static str> {
    needs(item["type"].as_str().unwrap_or("")).iter().filter(|(_, vars)| !vars.iter().any(|v| given(item, v))).map(|(name, _)| *name).collect()
}

/// 菜单里的一段字：空白归一，去掉 XML 不允许的字符（菜单的 XML 坏了整个打不开），太长的截断
fn short(s: &str) -> Option<String> {
    let s = crate::xml::clean(s).split_whitespace().collect::<Vec<_>>().join(" ");
    match s.chars().count() {
        0 => None,
        n if n > TITLE_CHARS => Some(format!("{}\u{2026}", s.chars().take(TITLE_CHARS).collect::<String>().trim_end())),
        _ => Some(s),
    }
}

/// 列表里怎么叫这条文献：「Lindqvist 2021」，缺作者或年份时用题名
fn name(item: &Value) -> String {
    let item = for_render(item);
    let who = ["author", "editor"].iter().find_map(|r| {
        let n = &item[*r][0];
        ["literal", "family", "given"].iter().find_map(|k| n[*k].as_str().and_then(short))
    });
    let first = &item["issued"]["date-parts"][0][0];
    let year = first.as_i64().map(|y| y.to_string()).or_else(|| first.as_str().and_then(short));
    let title = item["title"].as_str().and_then(short);
    match (who, year, title) {
        (Some(w), Some(y), _) => format!("{w} {y}"),
        (Some(w), None, Some(t)) => format!("{w}, {t}"),
        (Some(w), None, None) => w,
        (None, _, Some(t)) => t,
        (None, _, None) => "Untitled".into(),
    }
}

/// 比文字用：空白归一，去掉 Word 夹在文字里的控制字符（批注的锚点等）
fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_whitespace() || !c.is_control()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn differs(shown: &Option<String>, expected: &str) -> bool {
    shown.as_deref().is_some_and(|s| plain(s) != plain(expected))
}

/// `plan`：照现在的数据刷新会是什么样（`plan_refresh`）
pub fn review(plan: &Plan, shown: &Shown, shelf: &Shelf) -> Vec<Problem> {
    let mut out = Vec::new();
    // 引了却没有书目；书目或引文和现状对不上
    if !shown.citations.is_empty() && shown.bibliographies.is_empty() {
        out.push(Problem { at: At::Nowhere, text: "No bibliography".into() });
    }
    let stale = plan.citations.iter().find(|u| shown.citations.get(u.index).is_some_and(|s| differs(s, &u.text))).map(|u| At::Citation(u.index)).or_else(|| {
        let expected = plan.bibliography.paragraphs().iter().map(|p| super::runs_text(p)).collect::<Vec<_>>().join("\n");
        shown.bibliographies.iter().any(|b| differs(b, &expected)).then_some(At::Bibliography)
    });
    if let Some(at) = stale {
        out.push(Problem { at, text: "Not up to date: click Refresh".into() });
    }

    // 逐处看：数据丢了的引文，和每条文献第一次出现的地方
    let mut places: Vec<(usize, String)> = Vec::new();
    for i in &plan.issues {
        let what = match i {
            Issue::NoData { .. } => "its data is not in this document",
            Issue::MissingItem { .. } => "a reference cannot be found",
            // 全找不到的已经逐条列了；复制出来的重复引文刷新时自己换号
            Issue::AllMissing { .. } | Issue::Duplicate { .. } | Issue::NotCitation { .. } => continue,
        };
        let text = format!("Citation {}: {what}", i.index() + 1);
        if !places.iter().any(|(_, t)| *t == text) {
            places.push((i.index(), text));
        }
    }
    let mut seen = BTreeSet::new();
    for u in &plan.citations {
        let items: &[CiteItemRef] = plan.store.citations.get(&u.citation_id).map_or(&[], |c| &c.items);
        for r in items {
            let Some(item) = plan.store.items.get(&r.id).filter(|_| seen.insert(r.id.clone())) else { continue };
            let mut faults: Vec<String> = Vec::new();
            if shelf.trashed.contains(&r.id) {
                faults.push("in the Pith Trash".into());
            } else if !shelf.known.contains(&r.id) && !r.id.starts_with("zotero-") {
                // zotero-：转换 Zotero 时就不在库里，那时说过了，不算删掉的
                faults.push("not in your Pith library".into());
            }
            faults.extend(missing_fields(item).iter().map(|f| format!("no {f}")));
            if !faults.is_empty() {
                places.push((u.index, format!("{}: {}", name(item), faults.join(", "))));
            }
        }
    }
    places.sort_by_key(|(i, _)| *i);
    out.extend(places.into_iter().map(|(i, text)| Problem { at: At::Citation(i), text }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cite::fixture::{self, NumberedRender, NOW};
    use crate::cite::plan::{plan_refresh, DocCitation};
    use crate::cite::store::DocStore;
    use crate::cite::CitationData;
    use serde_json::json;
    use std::collections::BTreeMap;

    #[test]
    fn fields_go_by_type() {
        let m = |v: Value| missing_fields(&v);
        assert!(fixture::library().values().all(|v| missing_fields(v).is_empty()), "合成文献都是全的");
        assert_eq!(m(json!({ "type": "article-journal" })), ["author", "year", "title", "journal"]);
        assert_eq!(m(json!({ "type": "article-journal", "author": [{ "family": "" }], "issued": { "date-parts": [[]] }, "title": " ", "container-title": "J" })), ["author", "year", "title"]);
        // 同一份字段，类型不同要的不同
        let bare = |t: &str| json!({ "type": t, "title": "T", "issued": { "date-parts": [["2020"]] }, "editor": [{ "literal": "E" }] });
        assert_eq!(m(bare("book")), ["publisher"], "主编顶得上作者");
        assert_eq!(m(bare("chapter")), ["author", "book title", "publisher"]);
        assert_eq!(m(bare("thesis")), ["author", "university"]);
        assert_eq!(m(bare("webpage")), ["URL"]);
        assert!(m(bare("report")).is_empty());
        assert!(m(json!({ "type": "webpage", "title": "T", "URL": "https://example.org" })).is_empty(), "网页没有作者、日期不算缺");
        assert!(m(json!({ "type": "personal_communication" })).is_empty());
        // 待刊、写在 note 里的也算有
        let rest = |mut v: Value| {
            v["type"] = json!("article-journal");
            v["author"] = json!([{ "literal": "A" }]);
            v["title"] = json!("T");
            v["container-title"] = json!("J");
            v
        };
        assert!(m(rest(json!({ "issued": { "literal": "in press" } }))).is_empty());
        assert!(m(rest(json!({ "note": "PMID: 1\nissued: 2020" }))).is_empty());
        assert_eq!(m(rest(json!({ "note": "issued:" }))), ["year"]);
    }

    #[test]
    fn names_are_short() {
        assert_eq!(name(&fixture::library()["rl-item-0001"]), "Lindqvist 2021");
        assert_eq!(name(&fixture::library()["rl-item-0003"]), "王晓明 2020");
        assert_eq!(name(&json!({ "author": [{ "family": "Li" }], "title": "A  very\nlong title that keeps going on and on and on" })), "Li, A very long title that keeps going on an\u{2026}");
        assert_eq!(name(&json!({ "title": "T", "issued": { "date-parts": [[2020]] } })), "T");
        assert_eq!(name(&json!({})), "Untitled");
        // 机构名可以很长；库里的字可能带着控制字符、换行（菜单的 XML 装不下）
        let long = "Committee on the Study of ".repeat(9);
        assert_eq!(name(&json!({ "author": [{ "literal": long }], "issued": { "date-parts": [[2020]] } })), "Committee on the Study of Committee on t\u{2026} 2020");
        assert_eq!(name(&json!({ "author": [{ "family": "Li\u{b}\n\u{fffe} Wei" }], "title": "A\u{1}\tB" })), "Li Wei, A B");
        assert_eq!(name(&json!({ "author": [{ "literal": "\u{2}" }], "title": "T" })), "T");
    }

    struct Doc {
        lib: BTreeMap<String, Value>,
        store: DocStore,
        doc: Vec<DocCitation>,
        trashed: BTreeSet<String>,
    }

    impl Doc {
        /// 四处引文：1；3、2；5、6；1（同一条再引一次）
        fn new() -> Self {
            let mut store = DocStore::new("apa", NOW);
            let mut doc = Vec::new();
            for (id, items) in [("a", vec!["rl-item-0001"]), ("b", vec!["rl-item-0003", "rl-item-0002"]), ("c", vec!["rl-item-0005", "rl-item-0006"]), ("d", vec!["rl-item-0001"])] {
                store.citations.insert(id.into(), CitationData::new(items.into_iter().map(CiteItemRef::new).collect(), NOW));
                doc.push(DocCitation { tag: format!("pith:cite:{id}"), signature: None });
            }
            Doc { lib: fixture::library(), store, doc, trashed: BTreeSet::new() }
        }

        fn plan(&self) -> Plan {
            plan_refresh(&self.doc, &self.store, &self.lib, &NumberedRender, &mut || "new".into(), NOW).unwrap()
        }

        /// 刚刷新过的样子
        fn fresh(&self) -> (Vec<Option<String>>, Vec<Option<String>>) {
            let p = self.plan();
            let mut c = vec![None; self.doc.len()];
            for u in &p.citations {
                c[u.index] = Some(u.text.clone());
            }
            (c, vec![Some(p.bibliography.texts.join("\r"))])
        }

        fn review(&self, citations: &[Option<String>], bibliographies: &[Option<String>]) -> Vec<(At, String)> {
            let known = self.lib.keys().cloned().collect();
            review(&self.plan(), &Shown { citations, bibliographies }, &Shelf { known: &known, trashed: &self.trashed }).into_iter().map(|p| (p.at, p.text)).collect()
        }
    }

    #[test]
    fn a_fresh_document_is_clean() {
        let mut d = Doc::new();
        let (c, b) = d.fresh();
        assert!(d.review(&c, &b).is_empty());
        // 复制粘贴出来的重复引文、批注锚点、不换行空格都不算问题
        d.doc.push(DocCitation { tag: "pith:cite:a".into(), signature: None });
        let mut c = d.fresh().0;
        c[0] = Some("\u{5}[1]".into());
        c[1] = None;
        let b = b[0].as_ref().unwrap().replacen(' ', "\u{a0}", 1) + "\r";
        assert!(d.review(&c, &[Some(b)]).is_empty());
        // 没有引文、没有书目
        d.doc.clear();
        assert!(d.review(&[], &[]).is_empty());
    }

    #[test]
    fn deleted_and_incomplete_references_are_listed_once() {
        let mut d = Doc::new();
        let first = d.plan().store;
        d.store.items = first.items;
        d.trashed.insert("rl-item-0002".into());
        d.lib.remove("rl-item-0005");
        for key in ["issued", "container-title"] {
            d.lib.get_mut("rl-item-0001").unwrap().as_object_mut().unwrap().remove(key);
        }
        d.lib.get_mut("rl-item-0002").unwrap().as_object_mut().unwrap().remove("publisher");
        let (c, b) = d.fresh();
        assert_eq!(d.review(&c, &b), [
            (At::Citation(0), "Lindqvist, Civic attitudes in synthetic panels: no year, no journal".to_string()),
            (At::Citation(1), "Halvorsen 2018: in the Pith Trash, no publisher".to_string()),
            (At::Citation(2), "Lindqvist 2021: not in your Pith library".to_string()),
        ]);
    }

    /// 从 Zotero 转来、本来就不在库里的不算删掉的
    #[test]
    fn document_copies_from_zotero_are_not_deleted_ones() {
        let mut d = Doc::new();
        let mut snap = d.lib["rl-item-0006"].clone();
        snap["id"] = json!("zotero-u-X");
        d.store.items.insert("zotero-u-X".into(), snap);
        d.store.citations.insert("d".into(), CitationData::new(vec![CiteItemRef::new("zotero-u-X")], NOW));
        let (c, b) = d.fresh();
        assert!(d.review(&c, &b).is_empty());
    }

    #[test]
    fn missing_data_bibliography_and_refresh() {
        let mut d = Doc::new();
        d.doc.push(DocCitation { tag: "pith:cite:pasted".into(), signature: None });
        d.store.citations.insert("d".into(), CitationData::new(vec![CiteItemRef::new("nowhere"), CiteItemRef::new("nowhere-2"), CiteItemRef::new("rl-item-0001")], NOW));
        let (c, b) = d.fresh();
        let lost = [(At::Citation(3), "Citation 4: a reference cannot be found".to_string()), (At::Citation(4), "Citation 5: its data is not in this document".to_string())];
        assert_eq!(d.review(&c, &b), lost);
        assert_eq!(d.review(&c, &[])[0], (At::Nowhere, "No bibliography".into()));
        // 没刷新：引文对不上跳到第一处，只有书目对不上跳到书目；读不准的不比
        let old = |i: usize| {
            let mut c = c.clone();
            c[i] = Some("[9]".into());
            c
        };
        assert_eq!(d.review(&old(1), &b)[0], (At::Citation(1), "Not up to date: click Refresh".into()));
        assert_eq!(d.review(&c, &[Some("(No citations yet)".into())])[0], (At::Bibliography, "Not up to date: click Refresh".into()));
        assert_eq!(d.review(&c, &[None]), lost);
    }
}
