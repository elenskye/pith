//! 画布交回的 SVG 只收白名单里的：元素、属性、取值都列在 `src/lab/svg.json`，界面里重建时照同一张表。
//! 不收脚本、外链、样式表、动画、滤镜、写死的颜色。

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::OnceLock;

use regex::Regex;
use serde::Deserialize;

#[derive(Deserialize)]
struct Table {
    limits: Limits,
    values: BTreeMap<String, String>,
    common: BTreeMap<String, String>,
    elements: BTreeMap<String, BTreeMap<String, String>>,
}

#[derive(Deserialize)]
struct Limits {
    chars: usize,
    nodes: usize,
    depth: usize,
}

struct Rules {
    table: Table,
    values: HashMap<String, Regex>,
}

fn rules() -> &'static Rules {
    static RULES: OnceLock<Rules> = OnceLock::new();
    RULES.get_or_init(|| {
        let table: Table = serde_json::from_str(include_str!("../../../src/lab/svg.json")).expect("SVG 白名单有误");
        let values = table.values.iter()
            .map(|(name, pattern)| (name.clone(), Regex::new(&format!("^(?:{pattern})$")).expect("SVG 白名单的正则有误")))
            .collect();
        Rules { table, values }
    })
}

/// 一帧里读到的
#[derive(Debug, Default)]
pub(super) struct Seen {
    /// `data-mark` 的名字
    pub marks: BTreeSet<String>,
    /// `data-set`（参数, 值）
    pub sets: BTreeSet<(String, String)>,
    /// `data-drag` 的参数
    pub drags: BTreeSet<String>,
}

const XMLNS: &str = "http://www.w3.org/2000/svg";
/// 一帧最多列这么多处
const MOST: usize = 8;

/// 核对一帧：过了交回读到的，不过交回每处问题
pub(super) fn check(svg: &str) -> Result<Seen, Vec<String>> {
    let Rules { table, values } = rules();
    if svg.len() > table.limits.chars {
        return Err(vec![format!("SVG 超过 {} KB", table.limits.chars / 1024)]);
    }
    let doc = roxmltree::Document::parse_with_options(svg, roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: (table.limits.nodes * 3) as u32,
        ..Default::default()
    }).map_err(|e| vec![format!("SVG 不是合规的 XML：{e}")])?;
    let mut problems: Vec<String> = Vec::new();
    let mut say = |text: String| {
        if problems.len() < MOST && !problems.contains(&text) {
            problems.push(text);
        }
    };
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        say("最外层要是 <svg>".into());
    } else if !root.attribute("viewBox").is_some_and(view_box) {
        say("<svg> 要有 viewBox=\"0 0 宽 高\"".into());
    }
    let mut seen = Seen::default();
    let mut ids = BTreeSet::new();
    let mut refs = BTreeSet::new();
    let mut nodes = 0;
    let mut stack = vec![(root, 1usize)];
    while let Some((node, depth)) = stack.pop() {
        if depth > table.limits.depth {
            say(format!("SVG 嵌得超过 {} 层", table.limits.depth));
            continue;
        }
        nodes += 1;
        let name = node.tag_name().name();
        let Some(own) = table.elements.get(name).filter(|_| node.tag_name().namespace().is_none_or(|n| n == XMLNS)) else {
            say(format!("不收 <{name}>"));
            continue;
        };
        if name == "svg" && node != root {
            say("<svg> 只能在最外层".into());
        }
        for attr in node.attributes() {
            let key = attr.name();
            let rule = own.get(key).or_else(|| table.common.get(key)).filter(|_| attr.namespace().is_none());
            let Some(rule) = rule else {
                say(format!("<{name}> 不收属性 {key}"));
                continue;
            };
            let value = attr.value();
            if !values[rule].is_match(value) {
                let shown: String = value.chars().take(40).collect();
                let hint = if matches!(rule.as_str(), "paint" | "color") { "，颜色只用 var(--lab-…)" } else { "" };
                say(format!("<{name}> 的 {key}=\"{shown}\" 不行{hint}"));
                continue;
            }
            match key {
                "id" => {
                    if !ids.insert(value.to_string()) {
                        say(format!("id「{value}」重复"));
                    }
                }
                "data-mark" => seen.marks.extend(value.split(' ').map(str::to_string)),
                "data-drag" => {
                    let parts: Vec<&str> = value.split(' ').collect();
                    if parts[2].parse::<f64>().ok() == parts[3].parse().ok() {
                        say(format!("data-drag=\"{value}\" 的起点和终点一样"));
                    }
                    seen.drags.insert(parts[0].to_string());
                }
                "data-set" => {
                    if let Some((param, to)) = value.split_once('=') {
                        seen.sets.insert((param.into(), to.into()));
                    }
                }
                _ => {}
            }
            if let Some(id) = value.strip_prefix("url(#").and_then(|v| v.strip_suffix(')')) {
                refs.insert(id.to_string());
            }
        }
        stack.extend(node.children().filter(roxmltree::Node::is_element).map(|child| (child, depth + 1)));
    }
    if nodes > table.limits.nodes {
        say(format!("SVG 有 {nodes} 个元素，最多 {}", table.limits.nodes));
    }
    for id in refs.difference(&ids) {
        say(format!("url(#{id}) 指的元素不在这一帧里"));
    }
    if problems.is_empty() { Ok(seen) } else { Err(problems) }
}

fn view_box(value: &str) -> bool {
    let Ok(parts) = value.split([' ', ',']).filter(|p| !p.is_empty()).map(str::parse).collect::<Result<Vec<f64>, _>>() else { return false };
    parts.len() == 4 && parts.iter().all(|n| n.is_finite() && n.abs() <= 10_000.0) && parts[2] > 0.0 && parts[3] > 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(inner: &str) -> String {
        format!("<svg viewBox=\"0 0 720 480\">{inner}</svg>")
    }

    #[test]
    fn a_plain_chart_passes_and_reports_its_marks() {
        let seen = check(&frame(concat!(
            "<defs><linearGradient id=\"g\"><stop offset=\"0\" stop-color=\"var(--lab-1)\"/></linearGradient></defs>",
            "<g transform=\"translate(10, 20) rotate(-4)\" data-mark=\"prior post\"><path d=\"M0 0L10,10a1 1 0 0 1 2 2Z\" fill=\"url(#g)\" stroke=\"none\"/></g>",
            "<circle cx=\"4\" cy=\"5\" r=\"6\" fill=\"var(--lab-accent)\" data-drag=\"share x 40 680\"/>",
            "<text x=\"1\" y=\"2\" class=\"lab-label\" font-family=\"var(--lab-mono)\" data-set=\"me=tft\">合计 &lt; 分系</text>",
        ))).unwrap();
        assert_eq!(seen.marks.iter().map(String::as_str).collect::<Vec<_>>(), ["post", "prior"]);
        assert!(seen.drags.contains("share") && seen.sets.contains(&("me".into(), "tft".into())));
    }

    /// 界面重建时（src/lab/shell/svg.ts）照同一份例子测，两头收的、不收的一样
    #[test]
    fn both_sides_agree_on_the_shared_cases() {
        let cases: serde_json::Value = serde_json::from_str(include_str!("../../../src/lab/svg-cases.json")).unwrap();
        let text = |case: &serde_json::Value| match case.as_str() {
            Some(text) => text.to_string(),
            None => {
                let part = |key: &str| case[key].as_str().unwrap();
                format!("{}{}{}", part("head"), part("repeat").repeat(case["times"].as_u64().unwrap() as usize), part("tail"))
            }
        };
        for case in cases["ok"].as_array().unwrap() {
            assert!(check(&text(case)).is_ok(), "{case}：{:?}", check(&text(case)).unwrap_err());
        }
        for case in cases["bad"].as_array().unwrap() {
            assert!(check(&text(case)).is_err(), "{case}");
        }
    }

    #[test]
    fn anything_off_the_list_is_named() {
        for (inner, said) in [
            ("<script>1</script>", "<script>"),
            ("<foreignObject/>", "<foreignObject>"),
            ("<style>a{}</style>", "<style>"),
            ("<image href=\"x\"/>", "<image>"),
            ("<use href=\"#a\"/>", "<use>"),
            ("<animate/>", "<animate>"),
            ("<filter id=\"f\"/>", "<filter>"),
            ("<a href=\"https://example.com\"/>", "<a>"),
            ("<rect onclick=\"x()\"/>", "onclick"),
            ("<rect style=\"fill:red\"/>", "style"),
            ("<rect fill=\"#ff0000\"/>", "var(--lab-…)"),
            ("<rect fill=\"red\"/>", "var(--lab-…)"),
            ("<rect fill=\"url(https://example.com/a)\"/>", "不行"),
            ("<rect fill=\"url(#none)\"/>", "不在这一帧里"),
            ("<rect x=\"NaN\"/>", "不行"),
            ("<path d=\"M0 NaN\"/>", "不行"),
            ("<svg viewBox=\"0 0 1 1\"/>", "最外层"),
            ("<g id=\"a\"/><g id=\"a\"/>", "重复"),
            ("<g data-drag=\"a x 100 100.0\"/>", "起点和终点一样"),
            ("<text>&nbsp;</text>", "XML"),
            ("<g xmlns:x=\"http://www.w3.org/1999/xlink\" x:href=\"#a\"/>", "href"),
        ] {
            let problems = check(&frame(inner)).unwrap_err().join("；");
            assert!(problems.contains(said), "{inner} → {problems}");
        }
        assert!(check("<svg viewBox=\"0 0 e 720 480\"/>").unwrap_err()[0].contains("viewBox"));
        assert!(check("<svg></svg>").unwrap_err()[0].contains("viewBox"));
        assert!(check("<!DOCTYPE svg [<!ENTITY a \"b\">]><svg viewBox=\"0 0 1 1\"/>").is_err());
        assert!(check(&frame(&"<g/>".repeat(5001))).unwrap_err()[0].contains("5000") || check(&frame(&"<g/>".repeat(5001))).is_err());
        assert!(check(&frame(&("<g>".repeat(30) + &"</g>".repeat(30)))).unwrap_err()[0].contains("层"));
    }
}
