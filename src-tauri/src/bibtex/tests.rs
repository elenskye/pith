use std::collections::BTreeMap;

use rusqlite::Connection;
use serde_json::{Value, json};

use super::{Keys, export, load};
use crate::db::tests::{memory_db, temp_dir};
use crate::edit;
use crate::import::formats::{Format, Record, parse};

pub(crate) fn add(c: &Connection, item_type: &str, fields: Value, creators: Value) -> i64 {
    let id = edit::item_create(c, item_type, None).unwrap();
    edit::item_update(c, id, &serde_json::from_value(json!({"fields": fields, "creators": creators})).unwrap()).unwrap();
    id
}

/// 十几种类型各一条：（类型，字段，作者，应有的条目类型，应有的几行）
#[allow(clippy::type_complexity)]
fn samples() -> Vec<(&'static str, Value, Value, &'static str, Vec<&'static str>)> {
    let one = |family: &str, given: &str| json!([{"role": "author", "family": family, "given": given}]);
    let zh = |name: &str| json!([{"role": "author", "literal": name}]);
    vec![
        ("journalArticle", json!({"title": "Trust & turnout in ASEAN: 50% of {what} we know about C_4^{2} ~ $5 #1", "publicationTitle": "Journal of Synthetic Social Science",
            "journalAbbreviation": "J. Synth. Soc. Sci.", "volume": "12", "issue": "3", "pages": "45–67", "date": "2021-06-09", "DOI": "10.5555/rl_0001#a", "ISSN": "1234-5678",
            "url": "https://example.org/a_b?x=1&y=%20#z", "language": "en", "abstractNote": "Costs rise 5% — see C:\\temp\\new."}),
            json!([{"role": "author", "family": "van der Berg", "given": "Jan"}, {"role": "author", "family": "Smith", "given": "John, Jr."},
                {"role": "author", "family": "Ortega y Gasset", "given": "José"}, {"role": "author", "literal": "World Bank and IMF"}]),
            "article", vec![
                "title = {Trust \\& turnout in {ASEAN}: 50\\% of {\\textbraceleft}what{\\textbraceright} we know about {C}\\_4{\\textasciicircum}{\\textbraceleft}2{\\textbraceright} {\\textasciitilde} \\$5 \\#1},",
                "author = {van der Berg, Jan and Smith, Jr., John and {Ortega y Gasset}, José and {World Bank and IMF}},",
                "journal = {Journal of Synthetic Social Science},", "volume = {12},", "number = {3},", "pages = {45--67},",
                "year = {2021},", "month = jun,", "day = {9},", "doi = {10.5555/rl_0001#a},", "url = {https://example.org/a_b?x=1&y=%20#z},"]),
        ("journalArticle", json!({"title": "基于ASEAN数据的公众信任研究", "publicationTitle": "社会学研究", "volume": "36", "issue": "2", "pages": "1-20", "date": "2021"}),
            json!([{"role": "author", "literal": "张三"}, {"role": "author", "family": "李", "given": "四"}]),
            "article", vec!["author = {{张三} and {李四}},", "title = {基于{ASEAN}数据的公众信任研究},", "pages = {1--20},"]),
        ("newspaperArticle", json!({"title": "City votes", "publicationTitle": "The Sample Times", "section": "A", "pages": "3", "date": "2020-01-02"}), one("Reed", "Ann"),
            "article", vec!["journal = {The Sample Times},", "chapter = {A},"]),
        ("book", json!({"title": "The Art of Sampling", "publisher": "Example Press", "place": "New York", "edition": "2", "series": "Methods in Practice", "seriesNumber": "7",
            "date": "1999", "ISBN": "9780306406157", "numPages": "320"}),
            json!([{"role": "author", "family": "Müller", "given": "Zoë"}, {"role": "translator", "family": "Reed", "given": "Ann"}]),
            "book", vec!["title = {The {Art} of {Sampling}},", "address = {New York},", "publisher = {Example Press},", "number = {7},", "author = {Müller, Zoë},", "translator = {Reed, Ann},"]),
        ("bookSection", json!({"title": "Weights", "bookTitle": "Handbook of Surveys", "publisher": "Example Press", "pages": "10-20", "date": "2005"}),
            json!([{"role": "author", "family": "Okafor", "given": "Daniel"}, {"role": "editor", "family": "Park", "given": "Jiwon"}]),
            "incollection", vec!["booktitle = {Handbook of {Surveys}},", "editor = {Park, Jiwon},"]),
        ("conferencePaper", json!({"title": "Panel attrition", "proceedingsTitle": "Proceedings of SynthConf", "conferenceName": "SynthConf 2018", "publisher": "ACM", "place": "Oslo", "pages": "1-9", "date": "2018-05"}),
            one("Lindqvist", "Mara"), "inproceedings", vec!["booktitle = {Proceedings of {SynthConf}},", "eventtitle = {SynthConf 2018},", "address = {Oslo},"]),
        ("thesis", json!({"title": "流动人口的社会信任", "university": "示例大学", "place": "北京", "thesisType": "硕士学位论文", "date": "2019"}), zh("欧阳明"),
            "mastersthesis", vec!["type = {硕士学位论文},", "school = {示例大学},"]),
        ("thesis", json!({"title": "Essays on trust", "university": "Example University", "thesisType": "PhD thesis", "date": "2017"}), one("Katz", "Eva"),
            "phdthesis", vec!["school = {Example University},"]),
        ("report", json!({"title": "World Synthetic Report", "institution": "World Bank", "reportNumber": "WB-12", "reportType": "Working Paper", "place": "Washington, DC", "date": "2022"}),
            json!([{"role": "author", "literal": "World Bank"}]), "techreport", vec!["author = {{World Bank}},", "institution = {World Bank},", "number = {WB-12},", "type = {Working {Paper}},"]),
        ("preprint", json!({"title": "Attention to trust", "repository": "arXiv", "archiveID": "arXiv:2101.00001", "date": "2021-01", "url": "https://arxiv.org/abs/2101.00001"}), one("Vance", "Noor"),
            "misc", vec!["howpublished = {arXiv:2101.00001},", "publisher = {arXiv},"]),
        ("webpage", json!({"title": "统计公报", "websiteTitle": "国家统计局", "date": "2024-02-29", "url": "https://example.org/gb", "accessDate": "2026-11-07 10:00:00"}), zh("国家统计局"),
            "misc", vec!["author = {{国家统计局}},", "howpublished = {国家统计局},", "urldate = {2026-11-07},"]),
        ("standard", json!({"title": "信息与文献 参考文献著录规则", "number": "GB/T 7714—2015", "publisher": "中国标准出版社", "date": "2015"}), json!([]),
            "misc", vec!["howpublished = {GB/T 7714—2015},", "number = {GB/T 7714—2015},"]),
        ("dataset", json!({"title": "Synthetic Panel 2020", "repository": "Dataverse", "versionNumber": "2.1", "date": "2020", "DOI": "10.5555/ds.1"}), one("Ito", "Ken"),
            "misc", vec!["howpublished = {Dataverse},", "version = {2.1},"]),
        ("computerProgram", json!({"title": "surveykit", "company": "Example Labs", "versionNumber": "1.0", "date": "2023"}), json!([{"role": "programmer", "family": "Diaz", "given": "Lee"}]),
            "misc", vec!["author = {Diaz, Lee},", "howpublished = {Example Labs},"]),
        ("patent", json!({"title": "Survey device", "patentNumber": "US 1234567", "country": "United States", "date": "2010-03-02"}), json!([{"role": "inventor", "family": "Bell", "given": "Ada"}]),
            "patent", vec!["author = {Bell, Ada},", "number = {US 1234567},", "nationality = {United States},"]),
        ("manuscript", json!({"title": "Field notes", "manuscriptType": "Unpublished notes", "date": "1987", "extra": "Citation Key: notes:87\nPMID: 42\nBox 3 & 4"}), one("Hale", "Iris"),
            "unpublished", vec!["type = {Unpublished notes},", "note = {Box 3 \\& 4},", "pmid = {42},"]),
    ]
}

/// 花括号配平，按 BibTeX 的数法（不管反斜杠）
fn balanced(text: &str) {
    let mut depth = 0i32;
    for c in text.chars() {
        depth += match c { '{' => 1, '}' => -1, _ => 0 };
        assert!(depth >= 0, "{text}");
    }
    assert_eq!(depth, 0, "{text}");
}

fn read_back(text: &str) -> Vec<Record> {
    let parsed = parse(Format::Bibtex, text).unwrap();
    assert_eq!(parsed.warnings, Vec::<String>::new());
    parsed.records
}

fn people(list: impl IntoIterator<Item = (String, Option<String>, Option<String>, Option<String>)>) -> Vec<(String, String)> {
    // 「姓李名四」和整名「李四」是同一个人；程序员、发明人写成 author
    list.into_iter().map(|(role, f, g, l)| {
        let role = if matches!(role.as_str(), "editor" | "translator" | "bookAuthor") { role } else { "author".into() };
        (role, l.unwrap_or_else(|| {
            let (f, g) = (f.unwrap_or_default(), g.unwrap_or_default());
            if f.chars().any(crate::text::is_han) { format!("{f}{g}") } else { format!("{f}|{g}") }
        }))
    }).collect()
}

#[test]
fn every_type_maps_and_reads_back() {
    let c = memory_db();
    let samples = samples();
    let ids: Vec<i64> = samples.iter().map(|(ty, fields, creators, ..)| add(&c, ty, fields.clone(), creators.clone())).collect();
    let text = export(&c, &ids).unwrap();
    balanced(&text);
    assert_eq!(text, export(&c, &ids.iter().rev().copied().collect::<Vec<_>>()).unwrap(), "顺序不看怎么选的，逐字节一样");
    let entries: Vec<&str> = text.split("\n\n").collect();
    assert_eq!(entries.len(), samples.len());
    let records = read_back(&text);
    assert_eq!(records.len(), samples.len());
    for (i, (ty, fields, _, kind, lines)) in samples.iter().enumerate() {
        let entry = entries[i];
        assert!(entry.starts_with(&format!("@{kind}{{")), "{ty}：{entry}");
        for line in lines {
            assert!(entry.contains(&format!("\t{line}\n")), "{ty} 缺 {line}\n{entry}");
        }
        let (record, item) = (&records[i], load(&c, ids[i]).unwrap());
        assert_eq!(
            people(record.creators.iter().map(|p| (p.role.clone(), p.family.clone(), p.given.clone(), p.literal.clone()))),
            people(item.creators.iter().map(|p| (p.role.clone(), p.family.clone(), p.given.clone(), p.literal.clone()))), "{ty}");
        let date = record.date.as_ref().unwrap();
        let sort = item.date_sort.clone().unwrap();
        assert_eq!(format!("{:04}-{:02}-{:02}", date.year.unwrap(), date.month.unwrap_or(0), date.day.unwrap_or(0)), sort, "{ty}");
        // 类型没变的，写出去的字段原名读回；变成 @misc 的查题名、网址这些各类型都有的
        let same = record.item_type == *ty;
        for (name, value) in fields.as_object().unwrap() {
            let value = value.as_str().unwrap();
            let expected = match name.as_str() {
                "date" | "extra" | "number" | "manuscriptType" | "country" => continue,
                "pages" => value.replace('–', "-"),
                "accessDate" => value[..10].to_string(),
                _ => value.to_string(),
            };
            if same || matches!(name.as_str(), "title" | "url" | "DOI" | "versionNumber" | "publicationTitle") {
                assert_eq!(record.fields.get(name), Some(&expected), "{ty}.{name}\n{entry}");
            }
        }
    }
    let find = |ty: &str| records.iter().find(|r| r.item_type == ty).unwrap();
    assert_eq!(find("manuscript").source_key.as_deref(), Some("notes:87"));
    assert_eq!(find("manuscript").fields["extra"], "Box 3 & 4");
    assert_eq!(find("thesis").fields["thesisType"], "硕士学位论文");
}

#[test]
fn imported_entries_export_the_same_again() {
    let source = "@misc{x1,\n  title = {A {\\textit{Homo sapiens}} dataset},\n  howpublished = {CD-ROM},\n  eprint = {2101.1_2},\n  organization = {ACME \\& Co},\n  year = 2001\n}";
    let round = |text: &str| {
        let c = memory_db();
        for r in read_back(text) {
            let mut fields: BTreeMap<String, String> = r.fields.clone();
            fields.insert("date".into(), r.date.map(|d| d.raw).unwrap_or_default());
            let id = edit::item_create(&c, &r.item_type, None).unwrap();
            for (k, v) in &fields {
                c.execute("INSERT INTO item_fields (item_id, field, value) VALUES (?1, ?2, ?3) ON CONFLICT DO UPDATE SET value = ?3", rusqlite::params![id, k, v]).unwrap();
            }
            crate::fields::refresh_columns(&c, id, "2026-12-24T00:00:00.000Z").unwrap();
        }
        export(&c, &[1]).unwrap()
    };
    let once = round(source);
    assert!(once.contains("@misc{x1,") && once.contains("howpublished = {CD-ROM}") && once.contains("eprint = {2101.1_2}") && once.contains("organization = {ACME \\& Co}"), "{once}");
    assert_eq!(round(&once), once);
}

#[test]
fn markup_dashes_and_broken_tags() {
    use super::tex::{pages, text, title};
    assert_eq!(title("H<sub>2</sub>O and <i>Homo</i> sapiens"), "H\\textsubscript{2}{O} and \\textit{Homo} sapiens");
    assert_eq!(title("a <i>b"), "a {\\textless}i{\\textgreater}b", "没关上的当普通文字");
    assert_eq!(text("run --all --- now"), "run -{}-all -{}-{}- now");
    assert_eq!(text("a\\b {c"), "a{\\textbackslash}b {\\textbraceleft}c");
    assert_eq!(pages("S12 – S15, 20−22"), "S12--S15, 20--22");
    for odd in ["run --all", "tilde ~ and \\emph{x} \\ y", "}{", "100% <b & c>", "a\\~{}b"] {
        let entry = format!("@misc{{k,\n\ttitle = {{{}}},\n}}\n", title(odd));
        balanced(&entry);
        assert_eq!(read_back(&entry)[0].fields["title"], odd);
    }
}

#[test]
fn keys_do_not_collide_and_stay_put() {
    let c = memory_db();
    let zhang = |name: &str, title: &str, extra: &str| add(&c, "book", json!({"title": title, "date": "2019", "extra": extra}), json!([{"role": "author", "literal": name}]));
    let first = zhang("张三", "甲", "");
    let second = zhang("章四", "乙", "");
    let claimed = zhang("张五", "丙", "Citation Key: Zhang2019b");
    let third = zhang("张六", "丁", "");
    let fourth = zhang("张七", "戊", "citation key: 我的 键,{x}");
    let fifth = zhang("张八", "己", "Citation Key: zhang2019b");
    let keys = || { let k = Keys::load(&c).unwrap(); [first, second, claimed, third, fourth, fifth].map(|id| k.get(id).unwrap().to_string()) };
    let before = keys();
    assert_eq!(before, ["zhang2019", "zhang2019a", "Zhang2019b", "zhang2019c", "我的键x", "zhang2019ba"], "写明的先占，现算的让开；键不分大小写");
    edit::trash(&c, &[edit::Target::item(first)]).unwrap();
    assert_eq!(keys(), before, "进了回收站还占着");
    let loaded = Keys::load(&c).unwrap();
    let find = |key: &str| loaded.find(key).into_iter().map(|at| loaded.rows[at].id).collect::<Vec<_>>();
    assert_eq!(find("zhang2019"), vec![first]);
    assert_eq!(find("zhang2019b"), vec![fifth, claimed], "写明的原样优先，再不分大小写");
    let later = zhang("张九", "庚", "");
    assert_eq!(keys(), before, "新来的排在后面");
    assert_eq!(Keys::load(&c).unwrap().get(later), Some("zhang2019d"));
}

#[test]
fn thousands_of_keys_are_quick() {
    let c = memory_db();
    c.execute_batch(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000)
         INSERT INTO items (uid, item_type, title, year, created_at, updated_at) SELECT 'u' || i, 'book', '题名' || i, 1990 + i % 30, '', '' FROM n;
         INSERT INTO creators (item_id, role, literal, position) SELECT id, 'author', CASE id % 3 WHEN 0 THEN '张三' WHEN 1 THEN 'Smith' ELSE '王五' END, 0 FROM items;",
    ).unwrap();
    let start = std::time::Instant::now();
    let keys = Keys::load(&c).unwrap();
    eprintln!("5000 条：{:?}", start.elapsed());
    assert!(start.elapsed().as_millis() < 1500);
    let distinct: std::collections::HashSet<_> = (1..=5000).map(|i| keys.get(i).unwrap()).collect();
    assert_eq!(distinct.len(), 5000);
}

#[test]
fn a_collection_exports_what_its_list_shows() {
    let dir = temp_dir("bibtex-collection");
    let state = crate::AppState::init(crate::paths::DataPaths::new(dir.join("data")));
    let (parent, only) = state.with_db(|c| {
        let parent = edit::collection_create(c, "甲", None)?;
        let child = edit::collection_create(c, "乙", Some(parent))?;
        for (title, at) in [("One", parent), ("Two", child)] {
            let id = add(c, "book", json!({"title": title, "date": "2001"}), json!([]));
            edit::collection_add(c, at, &[edit::Target::item(id)])?;
        }
        Ok((parent, 1))
    }).unwrap();
    let out = dir.join("导出.bib");
    let run = |children: bool| super::export_to(&state, &out, vec![], Some(crate::library::Scope::Collection { id: parent, include_children: children }));
    assert_eq!(run(true), Ok(2));
    assert_eq!(std::fs::read_to_string(&out).unwrap().matches("@book").count(), 2);
    assert_eq!(run(false), Ok(1));
    assert_eq!(super::export_to(&state, &out, vec![only], None), Ok(1));
    let kept = std::fs::read(&out).unwrap();
    assert!(super::export_to(&state, &out, vec![], None).is_err());
    assert_eq!(std::fs::read(&out).unwrap(), kept, "没有可导出的不碰文件");
}

#[test]
fn a_failed_save_keeps_the_old_file() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = temp_dir("bibtex-save");
    let state = crate::AppState::init(crate::paths::DataPaths::new(dir.join("data")));
    let id = state.with_db(|c| Ok(add(c, "book", json!({"title": "One", "date": "2001"}), json!([])))).unwrap();
    let kept = dir.join("论文");
    std::fs::create_dir(&kept).unwrap();
    let out = kept.join("references.bib");
    std::fs::write(&out, "previous bibliography").unwrap();
    // 旁边放不下临时文件：不能退回去直接改写原文件
    std::fs::set_permissions(&kept, std::fs::Permissions::from_mode(0o555)).unwrap();
    let failed = super::export_to(&state, &out, vec![id], None);
    std::fs::set_permissions(&kept, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(failed.is_err());
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "previous bibliography");

    let link = dir.join("link.bib");
    symlink(&out, &link).unwrap();
    assert_eq!(super::export_to(&state, &link, vec![id], None), Ok(1));
    assert!(link.symlink_metadata().unwrap().is_symlink() && std::fs::read_to_string(&out).unwrap().starts_with("@book{"));
    assert_eq!(std::fs::read_dir(&kept).unwrap().count(), 1, "不留临时文件");

    // 盖掉的那份是什么权限还是什么权限；只读的不写
    let mode = || std::fs::metadata(&out).unwrap().permissions().mode() & 0o777;
    for (old, path, done) in [(0o600, &out, true), (0o640, &link, true), (0o444, &out, false)] {
        std::fs::write(&out, "previous bibliography").unwrap();
        std::fs::set_permissions(&out, std::fs::Permissions::from_mode(old)).unwrap();
        assert_eq!(super::export_to(&state, path, vec![id], None).is_ok(), done, "{old:o}");
        assert_eq!((mode(), std::fs::read_to_string(&out).unwrap().starts_with("@book{")), (old, done), "{old:o}");
    }
    // 失效的、指着自己的链接：报错，链接留着，不在它指的地方新建
    for (name, target) in [("broken.bib", "论文/missing.bib"), ("loop.bib", "loop.bib")] {
        let bad = dir.join(name);
        symlink(target, &bad).unwrap();
        assert!(super::export_to(&state, &bad, vec![id], None).is_err_and(|e| e.contains("链接")), "{name}");
        assert_eq!(std::fs::read_link(&bad).unwrap(), std::path::Path::new(target));
    }
    assert_eq!(std::fs::read_dir(&kept).unwrap().count(), 1);
}

#[test]
fn tags_and_contributors_come_back_whole() {
    let c = memory_db();
    let id = add(&c, "book", json!({"title": "One", "date": "2001"}), json!([
        {"role": "author", "family": "Reed", "given": "Ann"}, {"role": "contributor", "family": "Chan", "given": "Li"}, {"role": "contributor", "literal": "World Bank"}]));
    let tags = ["100% {x}", "D.C., USA", "a, b; c", "food;energy", "plain"];
    for tag in tags {
        edit::tags_add(&c, &[edit::Target::item(id)], tag).unwrap();
    }
    let text = export(&c, &[id]).unwrap();
    let record = &read_back(&text)[0];
    assert_eq!(record.tags, tags, "{text}");
    let who: Vec<_> = record.creators.iter().map(|p| (p.role.as_str(), p.family.as_deref(), p.given.as_deref(), p.literal.as_deref())).collect();
    assert_eq!(who, [("author", Some("Reed"), Some("Ann"), None), ("contributor", Some("Chan"), Some("Li"), None), ("contributor", None, None, Some("World Bank"))]);
    assert!(!record.fields.keys().any(|k| k.contains("collaborator")));
    // 普通的关键词列表照旧按逗号、分号切
    assert_eq!(read_back("@book{k, title = {T}, keywords = {{a, b}; c {D}, e}}")[0].tags, ["a", "b", "c D", "e"]);
}

/// 学位没写的不替它编一个：导出照样是学位论文（样式排成 [D]），读回还是空的
#[test]
fn a_thesis_keeps_the_degree_it_was_given() {
    let c = memory_db();
    for (given, kind, line) in [
        (None, "phdthesis", Some("type = {Thesis}")),
        (Some("PhD thesis"), "phdthesis", None),
        (Some("博士学位论文"), "phdthesis", Some("type = {博士学位论文}")),
        (Some("Master's thesis"), "mastersthesis", None),
        (Some("本科毕业论文"), "mastersthesis", Some("type = {本科毕业论文}")),
        (Some("Thesis"), "phdthesis", Some("type = {Thesis}")),
    ] {
        let id = add(&c, "thesis", json!({"title": "流动人口的社会信任", "university": "示例大学", "date": "2019", "thesisType": given.unwrap_or("")}), json!([]));
        let text = export(&c, &[id]).unwrap();
        assert!(text.starts_with(&format!("@{kind}{{")), "{given:?}\n{text}");
        assert_eq!(text.lines().find(|l| l.starts_with("\ttype =")).map(|l| l.trim().trim_end_matches(',')), line, "{text}");
        let record = &read_back(&text)[0];
        assert_eq!((record.item_type.as_str(), record.fields.get("thesisType").map(String::as_str)), ("thesis", given), "{text}");
        assert!(!record.fields.keys().any(|k| k.starts_with("bibtex:")), "{:?}", record.fields);
    }
    // 站主后来在 .bib 里写上了学位的照他写的
    let edited = "@phdthesis{k, title = {T}, type = {Habilitation}, pithtype = {thesis}}";
    assert_eq!(read_back(edited)[0].fields["thesisType"], "Habilitation");
    // 别处来的照旧：@phdthesis 就是博士
    assert_eq!(read_back("@phdthesis{k, title = {T}}")[0].fields["thesisType"], "PhD thesis");
}

/// 网页、预印本写成 @misc，读回还是原来的类型、字段在原来的栏
#[test]
fn webpages_and_preprints_come_back_as_they_were() {
    let c = memory_db();
    for (ty, fields) in [
        ("webpage", json!({"title": "统计公报", "websiteTitle": "国家统计局", "websiteType": "公报", "url": "https://example.org/gb"})),
        ("webpage", json!({"title": "没有网站名的一页"})),
        ("preprint", json!({"title": "Attention to trust", "repository": "arXiv", "archiveID": "arXiv:2101.00001", "genre": "Preprint"})),
        ("preprint", json!({"title": "Old numbers", "archiveID": "hep-th/9901001v2"})),
        ("preprint", json!({"title": "Trust in panels", "repository": "PsyArXiv", "archiveID": "osf.io/ab_1"})),
        ("preprint", json!({"title": "Only a server", "repository": "SocArXiv"})),
        ("preprint", json!({"title": "Nothing else"})),
        ("preprint", json!({"title": "A version", "repository": "arXiv", "archiveID": "arXiv:2101.00001v3", "extra": "arXiv: 2101.00001v2\narXiv: 2101.00002"})),
        ("preprint", json!({"title": "Two servers", "repository": "PsyArXiv", "archiveID": "osf.io/abc", "extra": "arXiv: 2101.00001v2"})),
        ("preprint", json!({"title": "Printed elsewhere", "repository": "arXiv", "archiveID": "arXiv:2101.00001", "bibtex:howpublished": "CD-ROM"})),
        ("journalArticle", json!({"title": "Two numbers", "extra": "arXiv: 2101.00001v2\nBox 3\narXiv: 2101.00002v1"})),
        ("journalArticle", json!({"title": "Another archive", "extra": "arXiv: 2101.00001v2", "bibtex:eprint": "123", "bibtex:eprinttype": "jstor"})),
    ] {
        let id = add(&c, ty, fields.clone(), json!([]));
        let text = export(&c, &[id]).unwrap();
        assert!(text.starts_with(if ty == "journalArticle" { "@article{" } else { "@misc{" }), "{text}");
        let record = &read_back(&text)[0];
        assert_eq!(record.item_type, ty, "{text}");
        let mut got = record.fields.clone();
        got.remove("citationKey");
        assert_eq!(serde_json::to_value(&got).unwrap(), fields, "{text}");
    }
    let text = export(&c, &[3]).unwrap();
    for line in ["howpublished = {arXiv:2101.00001}", "publisher = {arXiv}", "eprint = {2101.00001}", "archiveprefix = {arXiv}"] {
        assert!(text.contains(&format!("\t{line},\n")), "{line}\n{text}");
    }
    let text = export(&c, &[8]).unwrap();
    assert!(text.contains("\teprint = {2101.00001v3},\n"), "别的软件只读 eprint，版本号写在那里\n{text}");
    // 别处来的：arXiv 自己给的、biblatex 的写法、以前导出的、大小写不一的
    for source in [
        "@misc{a, title={T}, eprint={2101.00001}, archivePrefix={arXiv}, primaryClass={cs.CL}}",
        "@misc{a, title={T}, eprint={2101.00001}, eprinttype={arxiv}}",
        "@misc{a, title={T}, howpublished={arXiv:2101.00001}, publisher={arXiv}}",
        "@misc{a, title={T}, howpublished={arXiv:2101.00001}}",
    ] {
        let record = &read_back(source)[0];
        assert_eq!((record.item_type.as_str(), record.fields["archiveID"].as_str(), record.fields["repository"].as_str()), ("preprint", "arXiv:2101.00001", "arXiv"), "{source}");
    }
    // 正式发表的带着 arXiv 号（「额外」里的一行）：不印进 note，读回还在那一行
    let id = add(&c, "journalArticle", json!({"title": "T", "extra": "arXiv: 2101.00001v2\nBox 3"}), json!([]));
    let text = export(&c, &[id]).unwrap();
    assert!(text.contains("\tnote = {Box 3},\n") && text.contains("\teprint = {2101.00001v2},\n\tarchiveprefix = {arXiv},\n"), "{text}");
    let record = &read_back(&text)[0];
    assert_eq!((record.item_type.as_str(), crate::import::intake::arxiv_of("extra", &record.fields["extra"]).as_deref()), ("journalArticle", Some("2101.00001")), "{text}");
    // Zotero 默认带着分类；预印本自己的号又写了一遍的不印进 note
    let id = add(&c, "journalArticle", json!({"title": "T", "extra": "arXiv:2101.00001 [cs]"}), json!([]));
    let text = export(&c, &[id]).unwrap();
    assert!(text.contains("\teprint = {2101.00001},\n") && text.contains("\tprimaryclass = {cs},\n") && !text.contains("note"), "{text}");
    let id = add(&c, "preprint", json!({"title": "T", "repository": "arXiv", "archiveID": "arXiv:2101.00001", "extra": "arXiv:2101.00001 [cs]"}), json!([]));
    let text = export(&c, &[id]).unwrap();
    assert!(text.matches("eprint = ").count() == 1 && text.contains("\tprimaryclass = {cs},\n") && !text.contains("note"), "{text}");
    // 不是 arXiv 的照旧是普通文档，原字段留着
    for source in ["@misc{a, title={T}, howpublished={CD-ROM}}", "@misc{a, title={T}, eprint={2101.1_2}}", "@misc{a, title={T}, eprint={123}, eprinttype={jstor}}", "@misc{a, title={T}, howpublished={See arXiv:2101.00001 for more}}"] {
        assert_eq!(read_back(source)[0].item_type, "document", "{source}");
    }
}

/// 给真的 bibtex、biber 编一遍用：PITH_BIB_SAMPLE=<路径> cargo test -p pith --lib write_bib_sample -- --ignored
#[test]
#[ignore]
fn write_bib_sample() {
    let Some(path) = std::env::var_os("PITH_BIB_SAMPLE") else { return };
    let c = memory_db();
    let ids: Vec<i64> = samples().into_iter().map(|(ty, fields, creators, ..)| add(&c, ty, fields, creators)).collect();
    let mut text = export(&c, &ids).unwrap();
    text.push('\n');
    text.push_str(&super::verbatim_entry("unknown2020", "佚名. 没收进库的一篇 [J]. 示例学刊, 2020, 5(2): 11-19. 100% & more_{x}"));
    std::fs::write(path, text).unwrap();
}
