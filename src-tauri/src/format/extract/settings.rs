//! 规范的对象与属性表、确定性的数值换算和设置校验。

pub const TARGETS: &[(&str, &str)] = &[
    ("page", "页面"),
    ("body", "正文"),
    ("heading1", "一级标题"),
    ("heading2", "二级标题"),
    ("heading3", "三级标题"),
    ("heading4", "四级标题"),
    ("caption", "图题、表题"),
    ("table_text", "表内文字"),
    ("table_note", "表注"),
    ("figure", "图片所在段落"),
    ("footnote", "脚注"),
    ("bibliography", "参考文献表"),
    ("header_footer", "页眉页脚文字"),
    ("toc", "目录"),
    ("header", "页眉内容"),
    ("page_number", "页码"),
    ("layout", "版式"),
    ("table", "表格"),
    ("footnote_number", "脚注编号"),
    ("footnote_separator", "脚注分隔线"),
    ("equation", "编号公式"),
    ("toc_build", "目录生成"),
];

pub const PROPS: &[(&str, &str)] = &[
    ("paper", "纸张"),
    ("margin_top", "上边距"),
    ("margin_bottom", "下边距"),
    ("margin_left", "左边距"),
    ("margin_right", "右边距"),
    ("gutter", "装订线"),
    ("header_distance", "页眉距边界"),
    ("footer_distance", "页脚距边界"),
    ("mirror_margins", "双面对称页边距"),
    ("font_east_asia", "中文字体"),
    ("font_latin", "西文字体"),
    ("size", "字号"),
    ("bold", "加粗"),
    ("color", "颜色"),
    ("align", "对齐"),
    ("line_spacing", "行距（倍数）"),
    ("line_spacing_exact", "行距（固定值）"),
    ("space_before", "段前"),
    ("space_after", "段后"),
    ("first_line_indent", "首行缩进（字符）"),
    ("page_break_before", "段前分页"),
    ("tight_after_parent", "紧跟上一级标题时段前不空"),
    ("single_left", "单面 · 左"),
    ("single_center", "单面 · 中"),
    ("single_right", "单面 · 右"),
    ("odd_left", "双面奇数页 · 左"),
    ("odd_center", "双面奇数页 · 中"),
    ("odd_right", "双面奇数页 · 右"),
    ("even_left", "双面偶数页 · 左"),
    ("even_center", "双面偶数页 · 中"),
    ("even_right", "双面偶数页 · 右"),
    ("rule", "页眉下的横线"),
    ("front_format", "前置部分的数字"),
    ("body_format", "正文的数字"),
    ("body_on_odd_page", "正文从奇数页开始"),
    ("duplex_from_pages", "多少页起双面印制"),
    ("three_line", "三线表"),
    ("four_line", "合计行上加线（四线表）"),
    ("four_line_rule", "合计线粗细"),
    ("total_labels", "合计行的字"),
    ("format", "编号形式"),
    ("restart", "重新编号"),
    ("length", "长度"),
    ("width", "粗细"),
    ("continuation", "接续分隔线一起改"),
    ("number_right", "公式居中、编号靠右"),
    ("depth", "收几级标题"),
    ("title", "目录标题"),
    ("lang", "目录语言"),
];

const PAGE_PROPS: &[&str] = &["paper", "margin_top", "margin_bottom", "margin_left", "margin_right", "gutter", "header_distance", "footer_distance", "mirror_margins"];
const TEXT_PROPS: &[&str] = &["font_east_asia", "font_latin", "size", "bold", "color", "align", "line_spacing", "line_spacing_exact", "space_before", "space_after", "first_line_indent", "page_break_before"];
const HEADER_PROPS: &[&str] = &["single_left", "single_center", "single_right", "odd_left", "odd_center", "odd_right", "even_left", "even_center", "even_right", "rule"];

/// 一个对象能有哪些属性
fn props_of(target: &str) -> Vec<&'static str> {
    match target {
        "page" => PAGE_PROPS.to_vec(),
        "header" => HEADER_PROPS.to_vec(),
        "page_number" => vec!["align", "front_format", "body_format"],
        "layout" => vec!["body_on_odd_page", "duplex_from_pages"],
        "table" => vec!["three_line", "four_line", "four_line_rule", "total_labels"],
        "footnote_separator" => vec!["length", "width", "continuation"],
        "equation" => vec!["number_right"],
        "toc_build" => vec!["depth", "title", "lang"],
        "footnote_number" => vec!["format", "restart"],
        "heading2" | "heading3" | "heading4" => TEXT_PROPS.iter().copied().chain(["tight_after_parent"]).collect(),
        _ => TEXT_PROPS.to_vec(),
    }
}

pub fn label_of(table: &[(&str, &str)], key: &str) -> String {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| v.to_string()).unwrap_or_else(|| key.to_string())
}

const SIZES: &[(&str, f64)] = &[
    ("初号", 42.0),
    ("小初", 36.0),
    ("一号", 26.0),
    ("小一", 24.0),
    ("二号", 22.0),
    ("小二", 18.0),
    ("三号", 16.0),
    ("小三", 15.0),
    ("四号", 14.0),
    ("小四", 12.0),
    ("五号", 10.5),
    ("小五", 9.0),
    ("六号", 7.5),
    ("小六", 6.5),
    ("七号", 5.5),
    ("八号", 5.0),
];

/// 「30mm」「2.5 cm」「20磅」→（数值，单位）。单位：mm / cm / pt
fn quantity(s: &str) -> Option<(f64, &'static str)> {
    let t = s.trim().to_lowercase().replace(' ', "");
    for (suffix, unit) in [("mm", "mm"), ("毫米", "mm"), ("cm", "cm"), ("厘米", "cm"), ("pt", "pt"), ("磅", "pt"), ("inch", "in"), ("in", "in"), ("英寸", "in")] {
        if let Some(n) = t.strip_suffix(suffix) {
            return n.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0).map(|v| (v, unit));
        }
    }
    None
}

fn length_cm(s: &str) -> Result<f64, String> {
    match quantity(s) {
        Some((v, "mm")) => Ok(v / 10.0),
        Some((v, "cm")) => Ok(v),
        Some((v, "in")) => Ok(v * 2.54),
        Some((v, _)) => Ok(v * 2.54 / 72.0),
        None => Err("长度要带单位，如 30mm、2.5cm、1in".into()),
    }
    .and_then(|cm| if cm <= 20.0 { Ok((cm * 1000.0_f64).round() / 1000.0) } else { Err("长度超出页面".into()) })
}

fn points(s: &str) -> Result<f64, String> {
    match quantity(s) {
        Some((v, "pt")) => Ok(v),
        Some((v, "mm")) => Ok(v * 72.0 / 25.4),
        Some((v, "in")) => Ok(v * 72.0),
        Some((v, _)) => Ok(v * 72.0 / 2.54),
        None => s.trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0).ok_or_else(|| "要写磅值，如 20pt".to_string()),
    }
    .and_then(|pt| if pt <= 400.0 { Ok((pt * 100.0_f64).round() / 100.0) } else { Err("数值太大".into()) })
}

pub fn size_pt(s: &str) -> Result<f64, String> {
    let t = s.trim().replace(' ', "");
    if let Some((_, pt)) = SIZES.iter().find(|(name, _)| t == *name || t == name.trim_end_matches('号')) {
        return Ok(*pt);
    }
    points(&t).and_then(|pt| if (4.0..=72.0).contains(&pt) { Ok(pt) } else { Err("字号不在 4–72 磅之间".into()) }).map_err(|_| "字号写成「小四」「三号」或「12pt」".to_string())
}

/// 脚注分隔线的长度：带单位的长度，或版心宽度的几分之几（1/4、25%）
fn separator_length(s: &str) -> Result<Parsed, String> {
    let t = s.trim().replace(' ', "").replace('％', "%");
    let ratio = match (t.strip_suffix('%'), t.split_once('/')) {
        (Some(n), _) => n.parse::<f64>().ok().map(|v| v / 100.0),
        (None, Some((a, b))) => a.parse::<f64>().ok().zip(b.parse::<f64>().ok()).filter(|(_, b)| *b > 0.0).map(|(a, b)| a / b),
        _ => None,
    };
    match ratio {
        Some(r) if r > 0.0 && r <= 1.0 => Ok(Parsed::Ratio(r)),
        Some(_) => Err("写成版心宽度的几分之几时要在 0–1 之间，如 1/4、25%".into()),
        None => length_cm(s).ok().filter(|cm| *cm > 0.0).map(Parsed::Number).ok_or_else(|| "长度写 5cm，或版心宽度的几分之几（1/4、25%）".into()),
    }
}

/// 合计行的字：逗号、顿号分开，每个最多 10 字、最多 10 个
fn labels(s: &str) -> Vec<String> {
    s.split([',', '，', '、', ';', '；']).map(str::trim).filter(|x| !x.is_empty()).map(str::to_string).collect()
}

fn boolean(s: &str) -> Result<bool, String> {
    match s.trim().to_lowercase().as_str() {
        "true" | "是" => Ok(true),
        "false" | "否" => Ok(false),
        _ => Err("只能是 true 或 false".into()),
    }
}

/// 读懂的设置值
#[derive(Clone, Debug, PartialEq)]
pub enum Parsed {
    Text(String),
    Number(f64),
    Flag(bool),
    /// 版心宽度的几分之几（脚注分隔线的长度）
    Ratio(f64),
    /// 几个词（合计行的字）
    List(Vec<String>),
}

impl Parsed {
    /// 给人看的值（「12 磅」「3 cm」）
    pub fn display(&self, prop: &str) -> String {
        let num = |v: &f64| if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v}") };
        match (self, prop) {
            (Parsed::Number(v), "size" | "line_spacing_exact" | "space_before" | "space_after" | "four_line_rule" | "width") => format!("{} 磅", num(v)),
            (Parsed::Number(v), "line_spacing") => format!("{} 倍", num(v)),
            (Parsed::Number(v), "first_line_indent") => format!("{} 字符", num(v)),
            (Parsed::Number(v), "duplex_from_pages") => format!("{} 页", num(v)),
            (Parsed::Number(v), "depth") => format!("{} 级", num(v)),
            (Parsed::Number(v), _) => format!("{} cm", num(v)),
            (Parsed::Ratio(r), _) => format!("版心宽度的 {}%", num(&((r * 1000.0).round() / 10.0))),
            (Parsed::List(v), _) => v.join("、"),
            (Parsed::Flag(b), _) => if *b { "是" } else { "否" }.to_string(),
            (Parsed::Text(t), "front_format" | "body_format") => match t.as_str() {
                "upper_roman" => "大写罗马数字（Ⅰ、Ⅱ）",
                "lower_roman" => "小写罗马数字（ⅰ、ⅱ）",
                _ => "阿拉伯数字（1、2）",
            }
            .to_string(),
            (Parsed::Text(t), "format") => if t == "circled" { "带圈数字（①②③）" } else { "阿拉伯数字" }.to_string(),
            (Parsed::Text(t), "restart") => match t.as_str() {
                "each_page" => "每页重新编号",
                "each_section" => "每节重新编号",
                _ => "连续编号",
            }
            .to_string(),
            (Parsed::Text(t), "align") => match t.as_str() {
                "left" => "居左",
                "center" => "居中",
                "right" => "居右",
                _ => "两端对齐",
            }
            .to_string(),
            (Parsed::Text(t), _) => t.clone(),
        }
    }
}

/// 规范允许使用计划里的同义角色名。
pub(in crate::format) fn target_key(target: &str) -> String {
    let key = target.trim().to_ascii_lowercase();
    match key.as_str() {
        "normal" => "body".into(),
        "heading 1" | "heading 2" | "heading 3" | "heading 4" => key.replace(' ', ""),
        _ => key,
    }
}

pub fn parse_setting(target: &str, prop: &str, value: &str) -> Result<Parsed, String> {
    let key = target_key(target);
    let target = key.as_str();
    if !TARGETS.iter().any(|t| t.0 == target) {
        return Err(format!("target「{target}」不认识。可选：{}", TARGETS.iter().map(|t| t.0).collect::<Vec<_>>().join("、")));
    }
    let allowed = props_of(target);
    if !allowed.contains(&prop) {
        return Err(format!("target「{target}」的 prop「{prop}」不认识。可选：{}", allowed.join("、")));
    }
    let v = value.trim();
    let one_of = |table: &[(&str, &[&str])], hint: &str| -> Result<Parsed, String> {
        let low = v.to_lowercase();
        table.iter().find(|(_, names)| names.contains(&low.as_str())).map(|(k, _)| Parsed::Text(k.to_string())).ok_or_else(|| hint.to_string())
    };
    match prop {
        "align" if target == "page_number" => one_of(&[("left", &["left", "居左", "左"]), ("center", &["center", "居中", "中"]), ("right", &["right", "居右", "右"])], "页码位置只能是 left / center / right"),
        "single_left" | "single_center" | "single_right" | "odd_left" | "odd_center" | "odd_right" | "even_left" | "even_center" | "even_right" => {
            if v.is_empty() || v.chars().count() > 80 || v.contains(['\n', '\t']) {
                Err("页眉文字空着、太长或带换行".into())
            } else {
                Ok(Parsed::Text(v.to_string()))
            }
        }
        "rule" | "body_on_odd_page" | "three_line" | "four_line" | "tight_after_parent" | "mirror_margins" | "continuation" | "number_right" => boolean(v).map(Parsed::Flag),
        "front_format" | "body_format" => one_of(
            &[("upper_roman", &["upper_roman", "大写罗马数字", "罗马数字", "roman"]), ("lower_roman", &["lower_roman", "小写罗马数字"]), ("decimal", &["decimal", "阿拉伯数字", "arabic"])],
            "页码的数字形式只能是 upper_roman / lower_roman / decimal",
        ),
        "duplex_from_pages" => v.trim_end_matches('页').trim().parse::<f64>().ok().filter(|x| (1.0..=2000.0).contains(x) && x.fract() == 0.0).map(Parsed::Number).ok_or_else(|| "写页数，如 30".to_string()),
        "length" => separator_length(v),
        "four_line_rule" | "width" => points(v).ok().filter(|pt| (0.25..=6.0).contains(pt)).map(Parsed::Number).ok_or_else(|| "线的粗细写 0.25–6 磅，如 0.75pt".to_string()),
        "total_labels" => {
            let list = labels(v);
            if list.is_empty() || list.len() > 10 || list.iter().any(|x| x.chars().count() > 10) {
                Err("合计行的字写成「合计、总计」，最多 10 个、每个最多 10 字".into())
            } else {
                Ok(Parsed::List(list))
            }
        }
        "depth" => v.trim_end_matches('级').trim().parse::<f64>().ok().filter(|x| (1.0..=9.0).contains(x) && x.fract() == 0.0).map(Parsed::Number).ok_or_else(|| "目录收几级标题写 1–9".to_string()),
        "lang" => one_of(&[("zh", &["zh", "中文"]), ("en", &["en", "英文"])], "目录语言选 zh 或 en"),
        "title" => {
            if v.is_empty() || v.chars().count() > 20 || v.contains(['\n', '\t']) {
                Err("目录标题空着、太长或带换行".into())
            } else {
                Ok(Parsed::Text(v.to_string()))
            }
        }
        "format" => one_of(&[("circled", &["circled", "带圈数字", "①②③", "圈码"]), ("decimal", &["decimal", "阿拉伯数字"])], "脚注编号形式只能是 circled（①②③）/ decimal"),
        "restart" => one_of(&[("each_page", &["each_page", "每页"]), ("each_section", &["each_section", "每节"]), ("continuous", &["continuous", "连续"])], "脚注重新编号只能是 each_page / each_section / continuous"),
        "paper" => one_of(&[("A4", &["a4"]), ("Letter", &["letter"]), ("Legal", &["legal"])], "纸张可选 A4、Letter、Legal"),
        "margin_top" | "margin_bottom" | "margin_left" | "margin_right" | "gutter" | "header_distance" | "footer_distance" => length_cm(v).map(Parsed::Number),
        "font_east_asia" | "font_latin" => {
            if v.is_empty() || v.chars().count() > 40 {
                Err("字体名空着或太长".into())
            } else {
                Ok(Parsed::Text(v.to_string()))
            }
        }
        "size" => size_pt(v).map(Parsed::Number),
        "bold" | "page_break_before" => boolean(v).map(Parsed::Flag),
        "color" => {
            let hex = v.trim_start_matches('#').to_uppercase();
            if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) { Ok(Parsed::Text(hex)) } else { Err("颜色写六位十六进制，如 000000".into()) }
        }
        "align" => match v.to_lowercase().as_str() {
            a @ ("left" | "center" | "right" | "both") => Ok(Parsed::Text(a.to_string())),
            "justify" => Ok(Parsed::Text("both".into())),
            _ => Err("对齐只能是 left / center / right / both".into()),
        },
        "line_spacing" => v.trim_end_matches('倍').parse::<f64>().ok().filter(|x| (0.5..=5.0).contains(x)).map(Parsed::Number).ok_or_else(|| "行距倍数写成 1.5 这样".to_string()),
        "space_before" | "space_after" if v.ends_with('行') || v.to_ascii_lowercase().ends_with("line") || v.to_ascii_lowercase().ends_with("lines") => {
            Err("段前段后不收行，请写磅：按所在样式的行距折算，如 0.5 行 × 20 磅写 10pt".into())
        }
        "line_spacing_exact" | "space_before" | "space_after" => points(v).map(Parsed::Number),
        "first_line_indent" => v.trim_end_matches("字符").trim().parse::<f64>().ok().filter(|x| (0.0..=10.0).contains(x)).map(Parsed::Number).ok_or_else(|| "首行缩进写字符数，如 2".to_string()),
        _ => Err(format!("不认识的属性 {prop}")),
    }
}
