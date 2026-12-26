//! 由要求清单合成排版规范，处理冲突及默认值。

use std::collections::BTreeMap;

use engine_word::spec::{HeadingStyle, Spec, TextStyle, TocStyle};
use serde::Serialize;

use super::{Certainty, Handling, Requirement, Setting, settings::{Parsed, TARGETS, PROPS, label_of, parse_setting, target_key}};

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SpecLine {
    pub target: String,
    pub prop: String,
    pub target_label: String,
    pub prop_label: String,
    /// 给人看的值
    pub value: String,
    /// 来自哪条要求；None = 排版程序的默认做法
    pub requirement: Option<String>,
    pub certainty: Option<Certainty>,
    /// 默认做法的理由
    pub note: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Assembled {
    pub spec: Spec,
    /// 规范里每个值的来历
    pub lines: Vec<SpecLine>,
    /// 冲突、读不懂的值
    pub problems: Vec<String>,
    /// 合计行的字（引擎从计划里认，不在规范里）；空着用引擎默认的
    pub total_labels: Vec<String>,
}

/// 只对这一次有效的设置（`extra`）在来历里写的名字
pub const EXTRA: &str = "本次";

fn text_style<'a>(spec: &'a mut Spec, target: &str) -> &'a mut TextStyle {
    fn opt(o: &mut Option<TextStyle>) -> &mut TextStyle {
        o.get_or_insert_with(TextStyle::default)
    }
    fn toc(o: &mut Option<TocStyle>) -> &mut TextStyle {
        if !matches!(o, Some(TocStyle::Same(_))) {
            *o = Some(TocStyle::Same(TextStyle::default()));
        }
        match o {
            Some(TocStyle::Same(s)) => s,
            _ => unreachable!("刚写成 Same"),
        }
    }
    match target {
        "body" => &mut spec.body,
        "caption" => opt(&mut spec.caption),
        "table_text" => opt(&mut spec.table_text),
        "table_note" => opt(&mut spec.table_note),
        "figure" => opt(&mut spec.figure),
        "footnote" => opt(&mut spec.footnote),
        "bibliography" => opt(&mut spec.bibliography),
        "header_footer" => opt(&mut spec.header_footer),
        "toc" => toc(&mut spec.toc),
        heading => {
            let level = heading.trim_start_matches("heading").parse::<u8>().unwrap_or(1);
            if !spec.headings.iter().any(|h| h.level == level) {
                spec.headings.push(HeadingStyle { level, style: TextStyle::default() });
                spec.headings.sort_by_key(|h| h.level);
            }
            &mut spec.headings.iter_mut().find(|h| h.level == level).expect("刚加进去").style
        }
    }
}

fn put(spec: &mut Spec, target: &str, prop: &str, v: &Parsed) {
    let (num, flag, text) = match v {
        Parsed::Number(n) => (Some(*n), None, None),
        Parsed::Flag(b) => (None, Some(*b), None),
        Parsed::Text(t) => (None, None, Some(t.clone())),
        Parsed::Ratio(_) | Parsed::List(_) => (None, None, None),
    };
    if target == "page" {
        let p = &mut spec.page;
        match prop {
            "mirror_margins" => p.mirror_margins = flag,
            "paper" => p.paper = text.filter(|t| t == "A4"),
            "margin_top" => p.margins_cm.top = num,
            "margin_bottom" => p.margins_cm.bottom = num,
            "margin_left" => p.margins_cm.left = num,
            "margin_right" => p.margins_cm.right = num,
            "gutter" => p.gutter_cm = num,
            "header_distance" => p.header_cm = num,
            "footer_distance" => p.footer_cm = num,
            _ => {}
        }
        return;
    }
    let st = &mut spec.structure;
    match (target, prop) {
        ("header", "rule") => {
            st.header.get_or_insert_with(Default::default).rule = flag;
            return;
        }
        ("header", p) => {
            let h = st.header.get_or_insert_with(Default::default);
            let (line, side) = p.split_once('_').unwrap_or((p, ""));
            let line = match line {
                "single" => &mut h.single,
                "odd" => &mut h.odd,
                _ => &mut h.even,
            };
            match side {
                "left" => line.left = text,
                "center" => line.center = text,
                _ => line.right = text,
            }
            return;
        }
        ("page_number", p) => {
            let n = st.page_numbers.get_or_insert_with(Default::default);
            match p {
                "align" => n.align = text,
                "front_format" => n.front_format = text,
                _ => n.body_format = text,
            }
            return;
        }
        ("layout", "body_on_odd_page") => {
            st.body_on_odd_page = flag;
            return;
        }
        ("layout", _) => {
            st.duplex_from_pages = num.map(|n| n as u32);
            return;
        }
        ("table", p) => {
            match p {
                "three_line" => st.three_line_tables = flag,
                "four_line" => st.four_line_tables = flag,
                "four_line_rule" => st.four_line_rule_pt = num,
                _ => {}
            }
            return;
        }
        ("footnote_separator", p) => {
            let f = st.footnote_separator.get_or_insert_with(Default::default);
            match (p, v) {
                ("length", Parsed::Ratio(r)) => f.length_ratio = Some(*r),
                ("length", _) => f.length_cm = num,
                ("width", _) => f.width_pt = num,
                _ => f.continuation = flag,
            }
            return;
        }
        ("equation", _) => {
            st.equation_numbers = flag;
            return;
        }
        ("toc_build", p) => {
            let t = st.toc.get_or_insert_with(Default::default);
            match p {
                "depth" => t.depth = num.map(|n| n as u8),
                "lang" => t.lang = Some(if text.as_deref() == Some("en") { engine_word::lang::Lang::En } else { engine_word::lang::Lang::Zh }),
                _ => t.title = text,
            }
            return;
        }
        ("footnote_number", p) => {
            let f = st.footnote_numbering.get_or_insert_with(Default::default);
            if p == "format" { f.format = text } else { f.restart = text }
            return;
        }
        (h, "tight_after_parent") => {
            if let Some(level) = h.strip_prefix("heading").and_then(|n| n.parse::<u8>().ok())
                && flag == Some(true)
                && !st.tight_headings.contains(&level)
            {
                st.tight_headings.push(level);
                st.tight_headings.sort();
            }
            return;
        }
        _ => {}
    }
    let ts = text_style(spec, target);
    match prop {
        "font_east_asia" => ts.font_east_asia = text,
        "font_latin" => ts.font_latin = text,
        "size" => ts.size_pt = num,
        "bold" => ts.bold = flag,
        "color" => ts.color = text,
        "align" => ts.align = text,
        "line_spacing" => {
            ts.line_spacing = num;
            ts.line_spacing_exact_pt = None;
        }
        "line_spacing_exact" => {
            ts.line_spacing_exact_pt = num;
            ts.line_spacing = None;
        }
        "space_before" => ts.space_before_pt = num,
        "space_after" => ts.space_after_pt = num,
        "first_line_indent" => ts.first_line_indent_chars = num,
        "page_break_before" => ts.page_break_before = flag,
        _ => {}
    }
}

/// 同一项（对象 + 属性）被两条要求给了不同的值时谁说了算：明文 > 模板 > 推断
fn slot(prop: &str) -> &str {
    if prop == "line_spacing_exact" { "line_spacing" } else { prop }
}

const WHY_INDENT: &str = "正文有首行缩进，这类段落不该跟着缩进";
const WHY_SPACE: &str = "规范未指定时的样式段距";
const WHY_FOLLOW: &str = "规范没单独规定，随正文";
const WHY_COLOR: &str = "Word 自带的标题样式常带颜色";
const WHY_ALIGN: &str = "规范未指定时的样式对齐";
const WHY_FIGURE: &str = "固定行距会把图片裁掉，图片所在段落用单倍行距";

fn get(ts: &TextStyle, prop: &str) -> Option<Parsed> {
    match prop {
        "font_latin" => ts.font_latin.clone().map(Parsed::Text),
        "color" => ts.color.clone().map(Parsed::Text),
        "align" => ts.align.clone().map(Parsed::Text),
        "line_spacing" => ts.line_spacing.map(Parsed::Number),
        "line_spacing_exact" => ts.line_spacing_exact_pt.map(Parsed::Number),
        "space_before" => ts.space_before_pt.map(Parsed::Number),
        "space_after" => ts.space_after_pt.map(Parsed::Number),
        "first_line_indent" => ts.first_line_indent_chars.map(Parsed::Number),
        _ => None,
    }
}

fn defaults(spec: &mut Spec, lines: &mut Vec<SpecLine>) {
    let body = spec.body.clone();
    if body == TextStyle::default() {
        return;
    }
    let mut set = |spec: &mut Spec, target: &str, prop: &str, v: Parsed, why: &str| {
        let ts = text_style(spec, target);
        let taken = if slot(prop) == "line_spacing" { ts.line_spacing.is_some() || ts.line_spacing_exact_pt.is_some() } else { get(ts, prop).is_some() };
        if taken {
            return;
        }
        put(spec, target, prop, &v);
        lines.push(SpecLine { target: target.into(), prop: prop.into(), target_label: label_of(TARGETS, target), prop_label: label_of(PROPS, prop), value: v.display(prop), requirement: None, certainty: None, note: Some(why.into()) });
    };
    let zero = Parsed::Number(0.0);
    let indented = body.first_line_indent_chars.is_some_and(|v| v > 0.0);
    let line = body.line_spacing_exact_pt.map(|v| ("line_spacing_exact", Parsed::Number(v))).or(body.line_spacing.map(|v| ("line_spacing", Parsed::Number(v))));
    let latin = body.font_latin.clone().map(Parsed::Text);

    set(spec, "body", "align", Parsed::Text("both".into()), WHY_ALIGN);
    set(spec, "body", "space_before", zero.clone(), WHY_SPACE);
    set(spec, "body", "space_after", zero.clone(), WHY_SPACE);

    let headings: Vec<String> = spec.headings.iter().map(|h| format!("heading{}", h.level)).collect();
    let mut others: Vec<&str> = Vec::new();
    for (t, present) in [("caption", spec.caption.is_some()), ("table_text", spec.table_text.is_some()), ("table_note", spec.table_note.is_some()), ("toc", spec.toc.is_some()), ("footnote", spec.footnote.is_some()), ("bibliography", spec.bibliography.is_some()), ("header_footer", spec.header_footer.is_some())] {
        if present {
            others.push(t);
        }
    }
    for h in &headings {
        set(spec, h, "color", Parsed::Text("000000".into()), WHY_COLOR);
        set(spec, h, "space_before", zero.clone(), WHY_SPACE);
        set(spec, h, "space_after", zero.clone(), WHY_SPACE);
    }
    for t in headings.iter().map(String::as_str).chain(others.iter().copied()) {
        if indented && !matches!(t, "bibliography" | "header_footer") {
            set(spec, t, "first_line_indent", zero.clone(), WHY_INDENT);
        }
        if let Some(l) = &latin {
            set(spec, t, "font_latin", l.clone(), WHY_FOLLOW);
        }
        if let Some((prop, v)) = &line
            && !matches!(t, "footnote" | "header_footer")
        {
            set(spec, t, prop, v.clone(), WHY_FOLLOW);
        }
    }
    // 目录下次更新会照样式重排，挡在样式里
    if indented && spec.toc.is_none() {
        set(spec, "toc", "first_line_indent", zero.clone(), WHY_INDENT);
    }
    if spec.table_text.is_some() {
        set(spec, "table_text", "align", Parsed::Text("center".into()), WHY_ALIGN);
    }
    if spec.figure.is_some() {
        if body.line_spacing_exact_pt.is_some() {
            set(spec, "figure", "line_spacing", Parsed::Number(1.0), WHY_FIGURE);
        }
        set(spec, "figure", "align", Parsed::Text("center".into()), WHY_ALIGN);
        if indented {
            set(spec, "figure", "first_line_indent", zero, WHY_INDENT);
        }
    }
}

/// 四线表是三线表加一条合计线：引擎要两样一起开，合计线的粗细也只能跟着四线表写。
/// 规范只写了四线表时补上三线表；关了三线表或四线表的，把靠它的那几样去掉并说明。
/// 这一次（`EXTRA`）要四线表的，盖过规范里关着的三线表
fn settle_tables(spec: &mut Spec, lines: &mut Vec<SpecLine>, problems: &mut Vec<String>) {
    let st = &mut spec.structure;
    let once = |prop: &str| lines.iter().any(|l| l.target == "table" && l.prop == prop && l.requirement.as_deref() == Some(EXTRA));
    if st.four_line_tables == Some(true) && st.three_line_tables == Some(false) && once("four_line") && !once("three_line") {
        st.three_line_tables = None;
        lines.retain(|l| !(l.target == "table" && l.prop == "three_line"));
    }
    if st.four_line_tables == Some(true) {
        match st.three_line_tables {
            None => {
                st.three_line_tables = Some(true);
                lines.push(SpecLine { target: "table".into(), prop: "three_line".into(), target_label: label_of(TARGETS, "table"), prop_label: label_of(PROPS, "three_line"), value: Parsed::Flag(true).display("three_line"), requirement: None, certainty: None, note: Some("四线表是三线表加合计线".into()) });
            }
            Some(false) => {
                problems.push("三线表关着，四线表没有用上".into());
                st.four_line_tables = None;
                lines.retain(|l| !(l.target == "table" && l.prop == "four_line"));
            }
            Some(true) => {}
        }
    }
    if st.four_line_rule_pt.is_some() && st.four_line_tables != Some(true) {
        problems.push("没有开四线表，合计线的粗细没有用上".into());
        st.four_line_rule_pt = None;
        lines.retain(|l| !(l.target == "table" && l.prop == "four_line_rule"));
    }
}

pub fn assemble(name: &str, requirements: &[Requirement]) -> Assembled {
    assemble_with(name, requirements, &[])
}

/// `extra`：只对这一次有效的设置，盖过规范里的同一项
pub fn assemble_with(name: &str, requirements: &[Requirement], extra: &[Setting]) -> Assembled {
    let mut spec = Spec {
        name: name.to_string(),
        page: Default::default(),
        body: TextStyle::default(),
        headings: Vec::new(),
        caption: None,
        table_text: None,
        figure: None,
        footnote: None,
        bibliography: None,
        header_footer: None,
        toc: None,
        code: None,
        table_note: None,
        direct_formatting: Default::default(),
        update_fields_on_open: false,
        structure: Default::default(),
        abstract_zh_chars_method: None,
    };
    let mut chosen: BTreeMap<(String, String), (Parsed, String, Certainty, String)> = BTreeMap::new();
    let mut problems = Vec::new();
    for r in requirements.iter().filter(|r| r.enabled && r.handling == Handling::Auto && r.certainty != Certainty::Unspecified) {
        for s in &r.settings {
            let parsed = match parse_setting(&s.target, &s.prop, &s.value) {
                Ok(p) => p,
                Err(e) => {
                    problems.push(format!("{}：「{} · {} = {}」读不懂（{e}），没有进规范", r.id, label_of(TARGETS, &s.target), label_of(PROPS, &s.prop), s.value));
                    continue;
                }
            };
            let key = (target_key(&s.target), slot(&s.prop).to_string());
            let existing = chosen.get(&key).map(|(old, by, cert, _)| (old.clone(), by.clone(), *cert));
            match existing {
                Some((old, _, _)) if old == parsed => {}
                Some((_, by, cert)) => {
                    let wins = r.certainty < cert;
                    let (keep, drop) = if wins { (r.id.as_str(), by.as_str()) } else { (by.as_str(), r.id.as_str()) };
                    problems.push(format!("{by} 与 {} 对「{} · {}」给了不同的值，按 {keep} 的（确定度更高或在前）；{drop} 的没有用上", r.id, label_of(TARGETS, &s.target), label_of(PROPS, &s.prop)));
                    if wins {
                        chosen.insert(key, (parsed, r.id.clone(), r.certainty, s.prop.clone()));
                    }
                }
                None => {
                    chosen.insert(key, (parsed, r.id.clone(), r.certainty, s.prop.clone()));
                }
            }
        }
    }
    for s in extra {
        match parse_setting(&s.target, &s.prop, &s.value) {
            Ok(p) => {
                chosen.insert((target_key(&s.target), slot(&s.prop).to_string()), (p, EXTRA.into(), Certainty::Explicit, s.prop.clone()));
            }
            Err(e) => problems.push(format!("{EXTRA}：「{} · {} = {}」读不懂（{e}），没有用上", label_of(TARGETS, &s.target), label_of(PROPS, &s.prop), s.value)),
        }
    }
    let mut total_labels = Vec::new();
    let mut lines = Vec::new();
    for (target, target_label) in TARGETS {
        for (prop, prop_label) in PROPS {
            let Some((parsed, by, cert, real_prop)) = chosen.get(&(target.to_string(), slot(prop).to_string())) else { continue };
            if real_prop != prop {
                continue;
            }
            match (*prop, parsed) {
                ("total_labels", Parsed::List(v)) => total_labels = v.clone(),
                _ => put(&mut spec, target, prop, parsed),
            }
            lines.push(SpecLine { target: target.to_string(), prop: prop.to_string(), target_label: target_label.to_string(), prop_label: prop_label.to_string(), value: parsed.display(prop), requirement: Some(by.clone()), certainty: Some(*cert), note: None });
        }
    }
    settle_tables(&mut spec, &mut lines, &mut problems);
    defaults(&mut spec, &mut lines);
    let order = |l: &SpecLine| (TARGETS.iter().position(|t| t.0 == l.target), PROPS.iter().position(|p| p.0 == l.prop));
    lines.sort_by_key(order);
    if let Err(e) = spec.validate() {
        problems.push(format!("生成的规范有问题：{e}"));
    }
    Assembled { spec, lines, problems, total_labels }
}
