//! 著录的各种写法对库里的一批条目：一行一条，写着该对上哪条、要不要提醒。人名、题名、DOI 都是编的。
use serde_json::json;

use super::tests_bibtex::{add, setup, with_refs};
use crate::edit;

/// 键、类型、署名（`姓,名`；没有逗号是单栏；`译:` 开头是译者）、题名、年、DOI、刊名或出版社
const LIBRARY: &[(&str, &str, &str, &str, &str, &str, &str)] = &[
    ("trust", "journalArticle", "张三;李四;王五;周六", "流动人口的社会信任", "2019", "", "社会学研究"),
    ("fair", "book", "刘华", "教育公平研究", "2020", "", ""),
    ("meet", "conferencePaper", "何宁", "社区治理的转型", "2018", "", ""),
    ("bulletin", "webpage", "国家统计局", "年度就业统计公报", "2024", "", ""),
    ("manual", "webpage", "", "使用手册", "", "", ""),
    ("smith", "book", "[美] 约翰·史密斯;译:王芳", "调查研究导论", "2013", "", ""),
    ("env", "book", "李四", "环境保护", "2015", "", ""),
    ("mobility", "journalArticle", "Smith,Jane;Jones,Peter;White,Ana;Hill,Noah", "Trust and mobility", "2021", "", ""),
    ("season", "journalArticle", "Jane Smith", "Seasonal variation", "2018", "", ""),
    ("muller", "book", "Müller,Zoë", "Education in Asia", "2002", "", ""),
    ("theory", "journalArticle", "Lee,J", "Theory and practice", "2016", "", ""),
    ("reed", "journalArticle", "Reed,Ann", "Survey methods", "2015", "", ""),
    ("draft", "preprint", "Jones,Dan", "Civic life today", "2021", "", ""),
    ("final", "journalArticle", "Jones,Dan", "Civic life today", "2021", "10.5555/final", ""),
    ("welfare-m", "book", "张三", "社会保障制度", "2019", "", ""),
    ("welfare-j", "journalArticle", "张三", "社会保障制度", "2019", "", ""),
    ("data-2020", "book", "江月", "年度数据报告", "2020", "", ""),
    ("data-2024", "book", "江月", "年度数据报告", "2024", "", ""),
    ("health-js", "journalArticle", "Smith,John;Davis,Alice", "Community health", "2022", "", ""),
    ("health-as", "journalArticle", "Smith,Alice;Davis,John", "Community health", "2022", "", ""),
    ("chance", "book", "周敏", "教育机会研究", "2023", "", ""),
    ("chance-2", "book", "周敏", "教育机会研究（下）", "2023", "", ""),
    ("outcomes", "journalArticle", "Taylor,Sam", "Clinical outcomes", "2017", "", ""),
    ("outcomes-c", "journalArticle", "Taylor,Sam", "Clinical outcomes (children)", "2017", "", ""),
    ("panel-j", "journalArticle", "Smith,John;Jones,Alex", "Efficient panel design", "2020", "", ""),
    ("panel-k", "journalArticle", "Smith,John;King,Ann", "Efficient panel design", "2020", "", ""),
    ("child-ja", "journalArticle", "Smith,Jane", "Child development", "2020", "", "Journal of Childhood"),
    ("child-jo", "journalArticle", "Smith,John", "Child development", "2020", "", "Other Journal"),
    ("coast-ja", "journalArticle", "Smith,Jane", "Science in coastal communities", "2020", "", "Journal of Coastal Studies"),
    ("coast-jo", "journalArticle", "Smith,John", "Science in coastal communities", "2020", "", "Science"),
    ("care", "report", "U.S. Department of Health & Human Services", "A guide to primary care", "2023", "", ""),
    ("city", "book", "[英] 艾伦·格林", "城市比较方法", "2014", "", ""),
    ("men", "journalArticle", "Xu,Min", "Treatment in men", "2022", "", ""),
];

/// 稿子里的键、著录、该对上哪条（空的是退回）、提醒或原因里要有的字（空的是不该有提醒）
const REFERENCES: &[(&str, &str, &str, &str)] = &[
    // 平常的写法，不多一句提醒
    ("trust", "张三, 李四, 王五, 等. 流动人口的社会信任[J]. 社会学研究, 2019, 34(1): 1-15.", "trust", ""),
    ("trust", "张三，等．流动人口的社会信任［Ｊ］．社会学研究，２０１９．", "trust", ""),
    ("trust", "张 三. 流动人口的社会信任[J/OL]. 社会学研究, 2019[2025-02-01].", "trust", ""),
    ("fair", "刘华著. 教育公平研究[M]. 2版. 北京: 某社, 2020.", "fair", ""),
    ("meet", "何宁. 社区治理的转型[C]//张三. 某年会论文集. 上海: 某社, 2018: 10-12.", "meet", ""),
    ("bulletin", "国家统计局. 年度就业统计公报[EB/OL]. (2024-03-03)[2025-04-05]. https://example.org/2023.", "bulletin", ""),
    ("manual", "使用手册[EB/OL]. [2025-04-05]. https://example.org/doc.", "manual", ""),
    ("smith", "[美] 约翰·史密斯. 调查研究导论[M]. 王芳, 译. 北京: 某社, 2013.", "smith", ""),
    ("smith", "（美）约翰·史密斯 著，王芳 译. 调查研究导论[M]. 北京: 某社, 2013.", "smith", ""),
    ("smith", "[美]约翰·史密斯著, 王芳译. 调查研究导论[M]. 2013.", "smith", ""),
    ("mobility", "Smith, J., Jones, P., White, A., & Hill, N. (2021). Trust and mobility. *Survey Journal, 2*(3), 4–9.", "mobility", ""),
    ("mobility", "SMITH J, JONES P, WHITE A, et al. Trust and mobility[J]. Survey Journal, 2021, 2(3): 4-9.", "mobility", ""),
    ("mobility", "Smith et al. (2021a). Trust and mobility. Journal.", "mobility", ""),
    ("mobility", "Smith, J. and P. Jones (2021) 'Trust and mobility', Survey Journal, 2(3), pp. 4–9.", "mobility", ""),
    ("season", "Smith, J. (2018). Seasonal variation. Journal.", "season", ""),
    ("muller", "Muller, Z. K. (2002). Education in Asia (2nd ed.). Press.", "muller", ""),
    ("theory", "Lee, John. (2016). Theory and practice. J.", "theory", ""),
    ("care", "U.S. Department of Health & Human Services. (2023). A guide to primary care.", "care", ""),
    ("care", "U.S. Department of Health and Human Services. A guide to primary care[R]. 2023.", "care", ""),
    ("city", "[英]艾伦·格林 著，王欣、李琦 译. 城市比较方法[M]. 北京: 某社, 2014.", "city", ""),
    // 作者按人、按先后核
    ("care", "Services. (2023). A guide to primary care.", "", "不是同一篇"),
    ("trust", "李四, 张三. 流动人口的社会信任[J]. 2019.", "", "不是同一篇"),
    ("trust", "张三, 赵七, 等. 流动人口的社会信任[J]. 2019.", "", "不是同一篇"),
    ("trust", "等. 流动人口的社会信任[J]. 2019.", "", "不是同一篇"),
    ("mobility", "Jones, P., Smith, J., White, A., & Hill, N. (2021). Trust and mobility. J.", "", "不是同一篇"),
    ("mobility", "Smith, J., X. Jones. (2021). Trust and mobility. J.", "", "不是同一篇"),
    ("health-js", "Smith, A., & Davis, J. (2022). Community health. J.", "health-as", "键对上的是"),
    ("health-js", "Davis, A., & Smith, J. (2022). Community health. J.", "", "不是同一篇"),
    ("env", "（王五）. 环境保护[M]. 李四译, 2015.", "", "不是同一篇"),
    // 作者年份段写完了，后面的字是题名
    ("reed", "Reed, A. (2015). AI. *Survey methods, 4*(2), 1-2.", "", "不是同一篇"),
    ("reed", "Reed, A. (2015). 1984. Survey methods, 4(2), 1–2.", "", "不是同一篇"),
    // 刊名在题名里的不算
    ("coast-jo", "Smith, J. (2020). Science in coastal communities. J. Coast. Stud.", "coast-jo", "库里还有编号"),
    // 类型
    ("meet", "何宁. 社区治理的转型[D]. 上海: 某大学, 2018.", "", "不是同一篇"),
    ("welfare-m", "张三. 社会保障制度[J]. 社会学研究, 2019.", "welfare-j", "键对上的是"),
    ("welfare-j", "张三. 社会保障制度[M]. 上海: 甲社, 2019.", "welfare-m", "键对上的是"),
    ("env", "李四. 环境保护[J]. 期刊, 2015.", "", "不是同一篇"),
    // 出版年
    ("data-2020", "江月. 年度数据报告[M/OL]. 北京: 甲社, 2024[2025-01-01]. https://example.org/2020.", "data-2024", "键对上的是"),
    ("data-2024", "江月. 年度数据报告[M/OL]. 2020[2024-12-01].", "data-2020", "键对上的是"),
    ("data-2024", "江月. 年度数据报告[M]. ２０２０: 2019-2024.", "data-2020", "键对上的是"),
    // 更长的题名
    ("outcomes", "Taylor, S. (2017). Clinical outcomes (children aged 5–12). Journal of Medicine.", "outcomes", "children aged"),
    ("draft", "Jones, D. (2021). Civic life today. DOI:https://doi.org/10.5555/final", "final", "照DOI用了"),
    ("draft", "Jones, D. (2021). Civic life today. DOI：dx.doi.org/10.5555/final.", "final", "照DOI用了"),
    ("draft", "Jones, D. (2021). Civic life today. https://a.example.org/doi.org/10.5555/final", "draft", "库里还有编号"),
    ("final", "Jones, D. (2021). Civic life today. [Full text](https://a.example.org/doi.org/10.5555/other) https://doi.org/10.5555/final", "final", ""),
    ("chance", "周敏. 教育机会研究（下）. 2023.", "chance-2", "键对上的是"),
    ("chance", "周敏. 教育机会研究. 2023.", "chance", ""),
    ("outcomes", "Taylor, S. (2017). Clinical outcomes (children). Journal.", "outcomes-c", "键对上的是"),
    ("outcomes", "Taylor, S. (2017). Clinical outcomes (adults). Journal.", "outcomes", "「adults」"),
    ("outcomes", "Taylor, S. (2017). Clinical outcomes: Pediatric research. Journal.", "", "不是同一篇"),
    // DOI
    ("draft", "Jones, D. (2021). Civic life today. ＤＯＩ：１０．５５５５／ｆｉｎａｌ", "final", "照DOI"),
    ("draft", "Jones, D. (2021). Civic life today. https://doi.org/10.5555%2Ffinal?utm_source=pub", "final", "照DOI"),
    ("draft", "Jones, D. (2021). Civic life today. [DOI](https://doi.org/10.5555/final#page=1)", "final", "照DOI"),
    ("final", "Jones, D. (2021). Civic life today. doi:10.5555/other", "draft", "库里这条没有 DOI"),
    // 差一两个字
    ("men", "Xu, M. (2022). Treatment in women. J.", "", "《Treatment in men》差一两个字，核对一下"),
    // 几条都说得通
    ("panel-j", "Smith et al. (2020). Efficient panel design. J.", "panel-j", "库里还有编号"),
    ("x", "Smith et al. (2020). Efficient panel design. J.", "", "分不出是哪条"),
    ("panel-j", "Smith, J., & King, A. (2020). Efficient panel design. J.", "panel-k", "键对上的是"),
    ("child-jo", "Smith, J. (2020). Child development. *Journal of Childhood, 12*, 55–70.", "child-ja", "键对上的是"),
    ("child-jo", "Smith, J. (2020). Child development. Third Journal.", "child-jo", "库里还有编号"),
];

#[test]
fn ways_to_write_a_reference() {
    let (_tmp, state, dir) = setup("bib-refs-table");
    let mut ids = std::collections::HashMap::new();
    for (key, kind, names, title, date, doi, venue) in LIBRARY {
        let place = if *kind == "book" { "publisher" } else { "publicationTitle" };
        let mut fields = json!({"title": title, "extra": format!("Citation Key: {key}")});
        for (field, value) in [("date", date), ("DOI", doi), (place, venue)] {
            if !value.is_empty() {
                fields[field] = json!(value);
            }
        }
        let id = add(&state, kind, "", fields);
        let people: Vec<_> = names.split(';').filter(|n| !n.is_empty()).map(|n| {
            let (role, n) = n.strip_prefix("译:").map_or(("author", n), |n| ("translator", n));
            n.split_once(',').map_or(json!({"role": role, "literal": n}), |(f, g)| json!({"role": role, "family": f, "given": g}))
        }).collect();
        state.with_db(|c| edit::item_update(c, id, &serde_json::from_value(json!({"creators": people})).unwrap())).unwrap();
        ids.insert(id, *key);
    }
    let mut wrong = Vec::new();
    for (key, entry, want, word) in REFERENCES {
        let (out, _) = with_refs(&state, &dir, &[(key, entry)]);
        let got = out.matched.first().map_or("", |m| ids[&m.id]);
        let said = out.unmatched.first().map_or(out.notices.join("／"), |u| u.reason.clone());
        if got != *want || !said.contains(word) || (word.is_empty() && !said.is_empty()) {
            wrong.push(format!("{key} | {entry}\n  要 {want}「{word}」，得到 {got}「{said}」"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
