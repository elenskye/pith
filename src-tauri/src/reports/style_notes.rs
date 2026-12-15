//! `大纲.md` YAML 头的「格式」备注：解析校验、样式级套用（引擎 `style::apply`）与单段直接格式套用。

use std::collections::BTreeMap;

use engine_word::{
    Cancel, Document, NS_W,
    package::Package,
    read::ReadOptions,
    spec::TextStyle,
    structure::P_ORDER,
    style::{self, StyleSet},
    verify,
    xml::{self, El, Node, XmlDoc},
};
use yaml_rust2::Yaml;

use crate::format::extract::{Parsed, parse_setting, size_pt};

use super::{Problem, Rejected};

const OUTLINE: &str = "大纲.md";

/// OOXML CT_RPr 子元素顺序（覆盖 `TextStyle` 涉及的全部字级属性）。
const RPR_ORDER: &[&str] = &[
    "rStyle", "rFonts", "b", "bCs", "i", "iCs", "caps", "smallCaps", "strike", "dstrike",
    "outline", "shadow", "emboss", "imprint", "noProof", "snapToGrid", "vanish", "webHidden",
    "color", "spacing", "w", "kern", "position", "sz", "szCs", "highlight", "u", "effect",
    "bdr", "shd", "fitText", "vertAlign", "rtl", "cs", "em", "lang", "eastAsianLayout", "specVanish",
];

#[derive(Clone, Debug)]
pub(super) enum FormatTarget {
    Style(String),
    Paragraph(String),
}

#[derive(Clone, Debug)]
pub(super) struct FormatNote {
    pub(super) line: usize,
    pub(super) target: FormatTarget,
    pub(super) style: TextStyle,
}

fn scalar_string(value: &Yaml) -> Option<String> {
    match value {
        Yaml::String(s) | Yaml::Real(s) => Some(s.clone()),
        Yaml::Integer(n) => Some(n.to_string()),
        Yaml::Boolean(b) => Some(b.to_string()),
        _ => None,
    }
}

fn find_line_from(head: &str, needle: &str, from_line: usize, fallback: usize) -> usize {
    head.lines()
        .enumerate()
        .skip(from_line.saturating_sub(2))
        .find_map(|(i, line)| line.contains(needle).then_some(i + 2))
        .unwrap_or(fallback)
}

fn parse_align(value: &str) -> Result<String, String> {
    let normalized = match value.trim().to_lowercase().as_str() {
        "左对齐" | "居左" | "左" | "left" => "left",
        "居中" | "中" | "center" => "center",
        "右对齐" | "居右" | "右" | "right" => "right",
        "两端对齐" | "两端" | "both" | "justify" => "both",
        _ => return Err("对齐写成「左对齐」「居中」「右对齐」或「两端对齐」。".into()),
    };
    match parse_setting("body", "align", normalized)? {
        Parsed::Text(s) => Ok(s),
        _ => unreachable!(),
    }
}

fn parse_bool(value: &str) -> Result<bool, String> {
    match parse_setting("body", "bold", value) {
        Ok(Parsed::Flag(b)) => Ok(b),
        _ => Err("只能写「是」「否」或 true / false。".into()),
    }
}

fn parse_line_spacing(value: &str, ts: &mut TextStyle) -> Result<(), String> {
    let raw = value.trim();
    if raw.is_empty() {
        return Err("行距不能为空。".into());
    }
    let compact = raw.replace(' ', "");
    if matches!(compact.as_str(), "单倍" | "单倍行距") {
        ts.line_spacing = Some(1.0);
        ts.line_spacing_exact_pt = None;
        return Ok(());
    }
    if matches!(compact.as_str(), "双倍" | "双倍行距") {
        ts.line_spacing = Some(2.0);
        ts.line_spacing_exact_pt = None;
        return Ok(());
    }
    let lower = compact.to_lowercase();
    let is_exact = lower.starts_with("固定值")
        || lower.starts_with("固定")
        || lower.ends_with("pt")
        || lower.ends_with("磅")
        || lower.ends_with("mm")
        || lower.ends_with("毫米")
        || lower.ends_with("cm")
        || lower.ends_with("厘米");
    if is_exact {
        let stripped = compact
            .strip_prefix("固定值")
            .or_else(|| compact.strip_prefix("固定"))
            .unwrap_or(&compact);
        match parse_setting("body", "line_spacing_exact", stripped) {
            Ok(Parsed::Number(pt)) => {
                ts.line_spacing_exact_pt = Some(pt);
                ts.line_spacing = None;
                Ok(())
            }
            Err(_) => Err("固定行距写成「20 磅」或「固定值 20 磅」。".into()),
            _ => unreachable!(),
        }
    } else {
        let stripped = compact
            .strip_suffix("倍行距")
            .or_else(|| compact.strip_suffix("行距"))
            .or_else(|| compact.strip_suffix('倍'))
            .unwrap_or(&compact);
        match parse_setting("body", "line_spacing", stripped) {
            Ok(Parsed::Number(mult)) => {
                ts.line_spacing = Some(mult);
                ts.line_spacing_exact_pt = None;
                Ok(())
            }
            Err(_) => Err("行距写成「1.5 倍」「单倍」或「20 磅」。".into()),
            _ => unreachable!(),
        }
    }
}

fn parse_first_line_indent(value: &str) -> Result<f64, String> {
    let raw = value.trim();
    if matches!(raw, "无" | "不缩进") {
        return Ok(0.0);
    }
    let stripped = raw.strip_prefix("首行").unwrap_or(raw).trim();
    match parse_setting("body", "first_line_indent", stripped) {
        Ok(Parsed::Number(n)) => Ok(n),
        Err(e) => Err(e),
        _ => unreachable!(),
    }
}

fn parse_space_pt(prop: &str, value: &str) -> Result<f64, String> {
    let raw = value.trim();
    if matches!(raw, "无" | "0") {
        return Ok(0.0);
    }
    match parse_setting("body", prop, raw) {
        Ok(Parsed::Number(n)) => Ok(n),
        Err(e) => Err(e),
        _ => unreachable!(),
    }
}

fn apply_prop(ts: &mut TextStyle, prop: &str, value: &str) -> Result<(), String> {
    let val = value.trim();
    match prop {
        "字号" => {
            ts.size_pt = Some(size_pt(val)?);
        }
        "字体" => {
            let Parsed::Text(name) = parse_setting("body", "font_east_asia", val)? else {
                unreachable!()
            };
            if name.is_ascii() {
                ts.font_latin = Some(name);
            } else {
                ts.font_east_asia = Some(name);
            }
        }
        "中文字体" => {
            let Parsed::Text(name) = parse_setting("body", "font_east_asia", val)? else {
                unreachable!()
            };
            ts.font_east_asia = Some(name);
        }
        "西文字体" => {
            let Parsed::Text(name) = parse_setting("body", "font_latin", val)? else {
                unreachable!()
            };
            ts.font_latin = Some(name);
        }
        "加粗" => {
            ts.bold = Some(parse_bool(val)?);
        }
        "斜体" => {
            ts.italic = Some(parse_bool(val)?);
        }
        "颜色" => {
            let Parsed::Text(hex) = parse_setting("body", "color", val)? else {
                unreachable!()
            };
            ts.color = Some(hex);
        }
        "对齐" => {
            ts.align = Some(parse_align(val)?);
        }
        "首行缩进" => {
            ts.first_line_indent_chars = Some(parse_first_line_indent(val)?);
        }
        "行距" => {
            parse_line_spacing(val, ts)?;
        }
        "段前" => {
            ts.space_before_pt = Some(parse_space_pt("space_before", val)?);
        }
        "段后" => {
            ts.space_after_pt = Some(parse_space_pt("space_after", val)?);
        }
        "段前分页" => {
            ts.page_break_before = Some(parse_bool(val)?);
        }
        other => {
            return Err(format!("不认识的格式属性「{other}」。"));
        }
    }
    Ok(())
}

/// 解析 `大纲.md` YAML 头里的 `格式` 一节，错误收集进 `problems`。
pub(super) fn parse_notes(head: &str, yaml: &Yaml, problems: &mut Vec<Problem>) -> Vec<FormatNote> {
    let Some(map) = yaml.as_hash() else {
        return Vec::new();
    };
    for key in map.keys().filter_map(Yaml::as_str) {
        if matches!(key, "格式备注" | "排版格式" | "排版备注" | "格式说明") {
            let line = find_line_from(head, key, 2, 1);
            problems.push(Problem::new(OUTLINE, line, "format", format!("请把「{key}」写成「格式」。")));
        }
    }
    let Some(raw_list) = map.get(&Yaml::String("格式".into())) else {
        return Vec::new();
    };
    if matches!(raw_list, Yaml::Null) {
        return Vec::new();
    }
    let section_line = find_line_from(head, "格式", 2, 1);
    let Some(items) = raw_list.as_vec() else {
        problems.push(Problem::new(OUTLINE, section_line, "format", "「格式」须写成列表。"));
        return Vec::new();
    };
    let mut notes = Vec::new();
    let mut cursor_line = section_line;
    for (idx, item) in items.iter().enumerate() {
        let Some(fields) = item.as_hash() else {
            problems.push(Problem::new(OUTLINE, cursor_line, "format",
                format!("第 {} 条格式备注须为键值对象。", idx + 1)));
            continue;
        };
        let mut style_name = None;
        let mut para_prefix = None;
        let mut ts = TextStyle::default();
        let mut prop_count = 0usize;
        let mut item_line = find_line_from(head, "-", cursor_line + 1, cursor_line);

        for (k, v) in fields {
            let Some(key) = k.as_str() else {
                problems.push(Problem::new(OUTLINE, item_line, "format",
                    format!("第 {} 条格式备注的键须为文字。", idx + 1)));
                continue;
            };
            let line = find_line_from(head, key, item_line, item_line);
            match key {
                "样式" => {
                    item_line = line;
                    match scalar_string(v).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
                        Some(name) => style_name = Some(name),
                        None => problems.push(Problem::new(OUTLINE, item_line, "format", "「样式」不能为空。")),
                    }
                }
                "段落" => {
                    item_line = line;
                    match scalar_string(v).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
                        Some(prefix) => para_prefix = Some(prefix),
                        None => problems.push(Problem::new(OUTLINE, item_line, "format", "「段落」不能为空。")),
                    }
                }
                prop => {
                    prop_count += 1;
                    let Some(val) = scalar_string(v) else {
                        problems.push(Problem::new(OUTLINE, line, "format",
                            format!("格式属性「{prop}」的值须为文字或数字。")));
                        continue;
                    };
                    if let Err(err) = apply_prop(&mut ts, prop, &val) {
                        problems.push(Problem::new(OUTLINE, line, "format",
                            format!("格式属性「{prop}: {val}」有误：{err}")));
                    }
                }
            }
            if line > cursor_line {
                cursor_line = line;
            }
        }

        let target = match (style_name, para_prefix) {
            (Some(_), Some(_)) => {
                problems.push(Problem::new(OUTLINE, item_line, "format",
                    "一条格式备注不能同时写「样式」和「段落」。"));
                continue;
            }
            (Some(s), None) => FormatTarget::Style(s),
            (None, Some(p)) => FormatTarget::Paragraph(p),
            (None, None) => {
                problems.push(Problem::new(OUTLINE, item_line, "format",
                    format!("第 {} 条格式备注缺少「样式」或「段落」。", idx + 1)));
                continue;
            }
        };
        if prop_count == 0 {
            problems.push(Problem::new(OUTLINE, item_line, "format", "格式备注里没有写任何格式属性。"));
            continue;
        }
        notes.push(FormatNote { line: item_line, target, style: ts });
    }
    notes
}

/// 排版前先把样式级格式备注套进模板（用引擎 `style::apply_cancellable`）。
pub(super) fn apply_styles(
    template: &[u8], notes: &[FormatNote], problems: &mut Vec<Problem>, cancel: &Cancel,
) -> Result<Vec<u8>, Rejected> {
    let style_notes: Vec<_> = notes.iter()
        .filter_map(|n| match &n.target {
            FormatTarget::Style(name) => Some((n.line, StyleSet { style: name.clone(), set: n.style.clone() })),
            FormatTarget::Paragraph(_) => None,
        })
        .collect();
    if style_notes.is_empty() {
        return Ok(template.to_vec());
    }
    let Ok(mut doc) = Document::open(template) else {
        // 模板本身损坏时由后续模板检查统一报 template 问题。
        return Ok(template.to_vec());
    };
    let mut current = template.to_vec();
    for (line, set) in style_notes {
        if cancel.is_cancelled() {
            return Err(Rejected::Failed("排版已取消。".into()));
        }
        match style::apply_cancellable(&doc, std::slice::from_ref(&set), None, cancel) {
            Ok(styled) => {
                current = styled.bytes;
                doc = Document::open(&current)
                    .map_err(|e| Rejected::Failed(format!("套用样式格式备注后读不回模板：{e}")))?;
            }
            Err(_) if cancel.is_cancelled() => return Err(Rejected::Failed("排版已取消。".into())),
            Err(e) => {
                problems.push(Problem::new(OUTLINE, line, "format",
                    format!("套不了样式「{}」的格式备注：{e}", set.style)));
            }
        }
    }
    Ok(current)
}

struct RenderedProps {
    ppr: Option<El>,
    rpr: Option<El>,
}

/// 借引擎 `style::apply_cancellable` 把一份 `TextStyle` 渲染成规范的 `<w:pPr>` 与 `<w:rPr>`，
/// 避免手算 twips / half-points / OOXML 细节。
fn render_text_style(base_bytes: &[u8], ts: &TextStyle, cancel: &Cancel) -> Result<RenderedProps, Rejected> {
    let mut pkg = Package::read(base_bytes)
        .map_err(|e| Rejected::Failed(format!("读不了生成的 Word：{e}")))?;
    let styles_xml = pkg.get_str("word/styles.xml")
        .map_err(|e| Rejected::Failed(format!("读不了样式部件：{e}")))?;
    let mut styles_doc = xml::parse(&styles_xml)
        .map_err(|e| Rejected::Failed(format!("解析不了样式部件：{e}")))?;
    let prefix = styles_doc.prefix_of(NS_W).unwrap_or_else(|| "w".into());
    let tag = |local: &str| if prefix.is_empty() { local.to_string() } else { format!("{prefix}:{local}") };
    let attr = |local: &str| if prefix.is_empty() { local.to_string() } else { format!("{prefix}:{local}") };
    let probe_id = "PithFormatNoteProbe";
    styles_doc.root.children.retain(|n| !matches!(n, Node::El(el) if el.local() == "style" && el.attr(&attr("styleId")) == Some(probe_id)));
    let mut probe = El::new(tag("style"))
        .with_attr(&attr("type"), "paragraph")
        .with_attr(&attr("styleId"), probe_id);
    probe.children.push(Node::El(El::new(tag("name")).with_attr(&attr("val"), probe_id)));
    styles_doc.root.children.push(Node::El(probe));
    pkg.set("word/styles.xml", styles_doc.to_xml().into_bytes());
    let probe_bytes = pkg.write()
        .map_err(|e| Rejected::Failed(format!("写不出样式探测包：{e}")))?;
    let probe_doc = Document::open(&probe_bytes)
        .map_err(|e| Rejected::Failed(format!("打不开样式探测包：{e}")))?;
    let styled = style::apply_cancellable(
        &probe_doc,
        &[StyleSet { style: probe_id.into(), set: ts.clone() }],
        None,
        cancel,
    ).map_err(|e| {
        if cancel.is_cancelled() {
            Rejected::Failed("排版已取消。".into())
        } else {
            Rejected::Failed(format!("生成段落格式属性失败：{e}"))
        }
    })?;
    let out_pkg = Package::read(&styled.bytes)
        .map_err(|e| Rejected::Failed(format!("读不了样式探测结果：{e}")))?;
    let out_xml = out_pkg.get_str("word/styles.xml")
        .map_err(|e| Rejected::Failed(format!("读不了探测样式部件：{e}")))?;
    let out_doc = xml::parse(&out_xml)
        .map_err(|e| Rejected::Failed(format!("解析不了探测样式部件：{e}")))?;
    let el = out_doc.root.els()
        .find(|el| el.local() == "style" && el.attr(&attr("styleId")) == Some(probe_id))
        .ok_or_else(|| Rejected::Failed("找不到探测样式结果。".into()))?;
    let ppr = el.els().find(|c| c.local() == "pPr").cloned();
    let rpr = el.els().find(|c| c.local() == "rPr").cloned();
    Ok(RenderedProps { ppr, rpr })
}

fn qualified(prefix: &str, local: &str) -> String {
    if prefix.is_empty() { local.to_string() } else { format!("{prefix}:{local}") }
}

fn ensure_first_child<'a>(parent: &'a mut El, local: &str, prefix: &str) -> &'a mut El {
    if let Some(pos) = parent.children.iter().position(|n| matches!(n, Node::El(el) if el.local() == local)) {
        match &mut parent.children[pos] {
            Node::El(el) => return el,
            _ => unreachable!(),
        }
    }
    parent.children.insert(0, Node::El(El::new(qualified(prefix, local))));
    match &mut parent.children[0] {
        Node::El(el) => el,
        _ => unreachable!(),
    }
}

fn attr_local(name: &str) -> &str {
    name.split_once(':').map_or(name, |(_, local)| local)
}

fn merge_attrs_el(target: &mut El, incoming: &El, prefix: &str, order: &[&str]) {
    let local = incoming.local();
    let tag = qualified(prefix, local);
    let dst = target.ensure_child(&tag, prefix, order);
    match local {
        "spacing" => {
            let has = |keys: &[&str]| incoming.attrs.iter().any(|(k, _)| keys.contains(&attr_local(k)));
            if has(&["before", "beforeLines", "beforeAutospacing"]) {
                dst.remove_attrs_where(|k| matches!(attr_local(k), "before" | "beforeLines" | "beforeAutospacing"));
            }
            if has(&["after", "afterLines", "afterAutospacing"]) {
                dst.remove_attrs_where(|k| matches!(attr_local(k), "after" | "afterLines" | "afterAutospacing"));
            }
            if has(&["line", "lineRule"]) {
                dst.remove_attrs_where(|k| matches!(attr_local(k), "line" | "lineRule"));
            }
        }
        "ind" => {
            let has = |keys: &[&str]| incoming.attrs.iter().any(|(k, _)| keys.contains(&attr_local(k)));
            if has(&["firstLine", "firstLineChars", "hanging", "hangingChars"]) {
                dst.remove_attrs_where(|k| matches!(attr_local(k), "firstLine" | "firstLineChars" | "hanging" | "hangingChars"));
            }
        }
        "rFonts" => {
            let has = |keys: &[&str]| incoming.attrs.iter().any(|(k, _)| keys.contains(&attr_local(k)));
            if has(&["eastAsia"]) {
                dst.remove_attrs_where(|k| attr_local(k) == "eastAsiaTheme");
            }
            if has(&["ascii", "hAnsi", "cs"]) {
                dst.remove_attrs_where(|k| matches!(attr_local(k), "asciiTheme" | "hAnsiTheme" | "cstheme"));
            }
        }
        _ => {}
    }
    for (k, v) in &incoming.attrs {
        dst.set_attr(k, v);
    }
}

fn merge_pr(target: &mut El, incoming: &El, prefix: &str, order: &[&str]) {
    for child in incoming.els() {
        if matches!(child.local(), "spacing" | "ind" | "rFonts") {
            merge_attrs_el(target, child, prefix, order);
        } else {
            target.put_child(child.clone(), prefix, order);
        }
    }
}

fn is_text_run(run: &El) -> bool {
    run.els().any(|el| matches!(el.local(), "t" | "tab" | "br" | "cr"))
        && !run.els().any(|el| matches!(el.local(), "footnoteReference" | "endnoteReference" | "fldChar" | "instrText"))
}

fn apply_rpr_to_runs(container: &mut El, rpr: &El, prefix: &str) {
    for child in container.els_mut() {
        match child.local() {
            "r" if is_text_run(child) => {
                let dst = ensure_first_child(child, "rPr", prefix);
                merge_pr(dst, rpr, prefix, RPR_ORDER);
            }
            "hyperlink" | "sdt" | "sdtContent" => {
                apply_rpr_to_runs(child, rpr, prefix);
            }
            _ => {}
        }
    }
}

fn collect_body_paras<'a>(el: &'a mut El, out: &mut Vec<&'a mut El>) {
    for child in &mut el.children {
        let Node::El(child) = child else { continue };
        match child.local() {
            "p" => out.push(child),
            "tbl" | "tr" | "tc" | "sdt" | "sdtContent" => collect_body_paras(child, out),
            _ => {}
        }
    }
}

fn toc_entry(style: &str) -> bool {
    let style = style.trim().to_lowercase();
    style.starts_with("toc") || style.starts_with("目录")
}

/// 排版后把单段格式备注套进对应段落的直接格式；对不上的不挡，记进 `notices`。
pub(super) fn apply_paragraphs(
    bytes: &[u8], notes: &[FormatNote], front_paras: usize, notices: &mut Vec<String>,
    problems: &mut Vec<Problem>, cancel: &Cancel,
) -> Result<Vec<u8>, Rejected> {
    let para_notes: Vec<_> = notes.iter()
        .filter_map(|n| match &n.target {
            FormatTarget::Paragraph(prefix) => Some((prefix.as_str(), &n.style, n.line)),
            FormatTarget::Style(_) => None,
        })
        .collect();
    if para_notes.is_empty() {
        return Ok(bytes.to_vec());
    }
    let doc = Document::open(bytes)
        .map_err(|e| Rejected::Failed(format!("读不了生成的 Word：{e}")))?;
    let reading = doc.read(&ReadOptions::ALL)
        .map_err(|e| Rejected::Failed(format!("读不了生成的 Word 段落：{e}")))?;

    let mut targets: BTreeMap<usize, Vec<RenderedProps>> = BTreeMap::new();
    for (prefix, ts, line) in para_notes {
        if cancel.is_cancelled() {
            return Err(Rejected::Failed("排版已取消。".into()));
        }
        let matches: Vec<usize> = reading.paras.iter()
            // 目录条目和标题同字，不算
            .filter(|p| p.para > front_paras && !toc_entry(&p.style) && p.plain.trim_start().starts_with(prefix))
            .map(|p| p.para)
            .collect();
        let Some(&para_num) = matches.first() else {
            notices.push(format!("格式备注里的段落「{prefix}」没对上，跳过。"));
            continue;
        };
        if matches.len() > 1 {
            problems.push(Problem::new(OUTLINE, line, "format",
                format!("段首「{prefix}」对上了 {} 段，请补足段首文字。", matches.len())));
            continue;
        }
        let rendered = render_text_style(bytes, ts, cancel)?;
        targets.entry(para_num).or_default().push(rendered);
    }
    if targets.is_empty() {
        return Ok(bytes.to_vec());
    }

    let before_pkg = Package::read(bytes)
        .map_err(|e| Rejected::Failed(format!("读不了生成的 Word：{e}")))?;
    let before_snap = verify::snapshot(&before_pkg)
        .map_err(|e| Rejected::Failed(format!("拍不了保真快照：{e}")))?;
    let main = doc.main_part().to_string();
    let mut pkg = doc.into_package();
    let main_xml = pkg.get_str(&main)
        .map_err(|e| Rejected::Failed(format!("读不了正文部件：{e}")))?;
    let mut xml_doc: XmlDoc = xml::parse(&main_xml)
        .map_err(|e| Rejected::Failed(format!("解析不了正文部件：{e}")))?;
    let w_prefix = xml_doc.prefix_of(NS_W).unwrap_or_else(|| "w".into());
    let body = xml_doc.root.els_mut().find(|el| el.local() == "body")
        .ok_or_else(|| Rejected::Failed("生成的 Word 没有正文。".into()))?;
    let mut paras = Vec::new();
    collect_body_paras(body, &mut paras);

    for (para_num, styles) in targets {
        let Some(para_el) = para_num.checked_sub(1).and_then(|i| paras.get_mut(i)) else {
            continue;
        };
        for RenderedProps { ppr, rpr } in styles {
            if let Some(ppr) = ppr {
                let dst = ensure_first_child(para_el, "pPr", &w_prefix);
                merge_pr(dst, &ppr, &w_prefix, P_ORDER);
            }
            if let Some(rpr) = rpr {
                let dst_ppr = ensure_first_child(para_el, "pPr", &w_prefix);
                let rpr_tag = qualified(&w_prefix, "rPr");
                let dst_para_rpr = dst_ppr.ensure_child(&rpr_tag, &w_prefix, P_ORDER);
                merge_pr(dst_para_rpr, &rpr, &w_prefix, RPR_ORDER);
                apply_rpr_to_runs(para_el, &rpr, &w_prefix);
            }
        }
    }

    pkg.set(&main, xml_doc.to_xml().into_bytes());
    let out_bytes = pkg.write()
        .map_err(|e| Rejected::Failed(format!("写不出套用段落格式后的 Word：{e}")))?;
    let after_pkg = Package::read(&out_bytes)
        .map_err(|e| Rejected::Failed(format!("核对段落格式结果失败：{e}")))?;
    let after_snap = verify::snapshot(&after_pkg)
        .map_err(|e| Rejected::Failed(format!("核对段落格式快照失败：{e}")))?;
    let diffs = verify::compare(&before_snap, &after_snap);
    if !diffs.is_empty() {
        return Err(Rejected::Failed(format!("套用段落格式后保真核对未通过（{} 处差异）。", diffs.len())));
    }
    Document::open(&out_bytes)
        .map_err(|e| Rejected::Failed(format!("套用段落格式后的 Word 打不开：{e}")))?;
    Ok(out_bytes)
}

#[cfg(test)]
mod probe_tests {
    use super::*;

    /// 「加粗: 否」要写成显式的 `<w:b w:val="0"/>`（省掉的话盖不住样式带来的加粗）
    #[test]
    fn bold_off_is_written_explicitly() {
        let made = engine_word::create::docx(&engine_word::neutral::from_markdown("### 三级标题\n\n正文。", &[]), &engine_word::create::Options::default()).unwrap();
        let ts = TextStyle { bold: Some(false), ..Default::default() };
        let rendered = render_text_style(&made.bytes, &ts, &Cancel::new()).unwrap();
        let rpr = rendered.rpr.expect("要有 rPr");
        let b = rpr.els().find(|c| c.local() == "b").expect("要有 <w:b>");
        assert!(matches!(b.attr("w:val"), Some("0" | "false")), "{:?}", b.attr("w:val"));
    }
}
