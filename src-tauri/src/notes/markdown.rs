use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;
use yaml_rust2::{Yaml, YamlLoader};

use super::Draft;

pub(crate) fn split_head(text: &str) -> Result<(&str, &str), String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.split_inclusive('\n');
    let Some(first) = lines.next().filter(|line| line.trim_end() == "---") else {
        return Ok(("", text));
    };
    let mut end = first.len();
    for line in lines {
        if line.trim_end() == "---" {
            return Ok((&text[first.len()..end], &text[end + line.len()..]));
        }
        end += line.len();
    }
    Err("YAML 头部缺结束线，请补一行 ---。".into())
}

pub(crate) fn yaml(head: &str) -> Result<Yaml, String> {
    let mut docs = YamlLoader::load_from_str(head).map_err(|_| "YAML 头部格式有误，请检查缩进和引号。")?;
    if docs.is_empty() {
        return Ok(Yaml::Null);
    }
    if docs.len() != 1 || docs[0].as_hash().is_none() {
        return Err("YAML 头部请按字段名和值填写。".into());
    }
    Ok(docs.remove(0))
}

/// 头部里的一段映射换成 JSON；不是映射的是 `None`
pub(crate) fn mapping(fields: &Yaml) -> Option<serde_json::Value> {
    use serde_json::Value;
    fn json(y: &Yaml) -> Value {
        match y {
            Yaml::String(s) => Value::String(s.clone()),
            Yaml::Integer(n) => (*n).into(),
            Yaml::Real(_) => y.as_f64().and_then(serde_json::Number::from_f64).map_or(Value::Null, Value::Number),
            Yaml::Boolean(b) => Value::Bool(*b),
            Yaml::Array(list) => list.iter().map(json).collect(),
            Yaml::Hash(map) => map.iter().filter_map(|(k, v)| Some((k.as_str()?.to_string(), json(v)))).collect::<serde_json::Map<_, _>>().into(),
            _ => Value::Null,
        }
    }
    fields.as_hash().map(|_| json(fields))
}

pub(super) fn replace_head(fields: &Yaml, body: &str) -> Result<String, String> {
    let mut head = String::new();
    yaml_rust2::YamlEmitter::new(&mut head).dump(fields).map_err(crate::common::err)?;
    Ok(format!("{head}\n---\n{body}"))
}

impl Draft {
    pub fn from_markdown(text: &str) -> Result<Self, String> {
        let (head, body) = split_head(text)?;
        let fields = yaml(head)?;
        let string = |key: &str| -> Result<Option<String>, String> {
            match &fields[key] {
                Yaml::BadValue | Yaml::Null => Ok(None),
                Yaml::String(s) => Ok(Some(s.clone())),
                _ => Err(format!("{key} 请写成一段文字。")),
            }
        };
        let answers = match &fields["answers"] {
            Yaml::BadValue | Yaml::Null => Vec::new(),
            Yaml::Array(items) => items.iter().map(|item| item.as_str().map(str::to_string).ok_or("answers 请写成文字列表。")).collect::<Result<_, _>>()?,
            _ => return Err("answers 请写成文字列表。".into()),
        };
        let as_of = match &fields["as_of"] {
            Yaml::Integer(year) => Some(year.to_string()),
            _ => string("as_of")?,
        };
        let supersedes: Vec<String> = match &fields["supersedes"] {
            Yaml::Array(items) => items.iter().map(|item| item.as_str().map(str::to_string).ok_or("supersedes 请写成一个或一串编号。")).collect::<Result<_, _>>()?,
            _ => string("supersedes")?.into_iter().collect(),
        };
        let mut supersedes: Vec<String> = supersedes.into_iter().map(|id| id.trim().to_string()).filter(|id| !id.is_empty()).collect();
        // 索引按行存一串编号
        if supersedes.iter().any(|id| id.contains(char::is_whitespace)) { return Err("supersedes 一项只写一个编号。".into()); }
        let mut seen = std::collections::HashSet::new();
        supersedes.retain(|id| seen.insert(id.clone()));
        Ok(Self {
            claim: string("claim")?.unwrap_or_default(),
            answers, as_of,
            confidence: string("confidence")?.unwrap_or_default(),
            supersedes,
            body: body.to_string(),
        })
    }
}

/// 小标题的中英对应。传入标题文字，不带 #。
pub fn section_key(heading: &str) -> Option<&'static str> {
    match heading.trim().to_ascii_lowercase().as_str() {
        "结论" | "conclusion" => Some("conclusion"),
        "依据" | "evidence" => Some("evidence"),
        "条件和例外" | "conditions and exceptions" => Some("conditions"),
        "未解决" | "open questions" => Some("open"),
        "相关" | "related" => Some("related"),
        _ => None,
    }
}

/// 一行 Markdown 在结构上是什么
pub(crate) enum Line<'a> {
    /// ATX 小标题的字（去掉了前后空白和结尾的 #）
    Heading(&'a str),
    /// 围栏开、关的那一行
    Fence,
    Text,
}

/// 逐行认结构：只认 ATX 小标题和围栏；缩进超过 3 格的是代码，不开围栏、不算小标题；围栏里的行都是正文。
/// 笔记校验和切索引（`studio_index::section`）共用这一套
pub(crate) fn structure(body: &str) -> Vec<(&str, Line<'_>)> {
    let mut fence: Option<(u8, usize)> = None;
    let mut out = Vec::new();
    for raw in body.lines() {
        let line = raw.trim_end();
        let content = line.trim_start_matches(' ');
        if line.len() - content.len() > 3 {
            out.push((raw, Line::Text));
            continue;
        }
        let marker = content.bytes().next().unwrap_or_default();
        let run = content.bytes().take_while(|&b| b == marker).count();
        if let Some((open, width)) = fence {
            if marker == open && run >= width && content[run..].is_empty() {
                fence = None;
                out.push((raw, Line::Fence));
            } else {
                out.push((raw, Line::Text));
            }
            continue;
        }
        // 反引号的围栏后面不能再有反引号：那是一行里的代码
        if run >= 3 && (marker == b'~' || (marker == b'`' && !content[run..].contains('`'))) {
            fence = Some((marker, run));
            out.push((raw, Line::Fence));
            continue;
        }
        if marker != b'#' || !(1..=6).contains(&run) || !(content[run..].is_empty() || content[run..].starts_with([' ', '\t'])) {
            out.push((raw, Line::Text));
            continue;
        }
        let title = &content[run..];
        let stripped = title.trim_end_matches('#');
        let title = if stripped.is_empty() || stripped.ends_with([' ', '\t']) { stripped } else { title };
        out.push((raw, Line::Heading(title.trim())));
    }
    out
}

pub(super) fn validate(draft: &Draft) -> Result<Vec<String>, String> {
    if draft.claim.trim().is_empty() {
        return Err("claim 不能为空，请写一句结论。".into());
    }
    if !matches!(draft.confidence.trim(), "高" | "中" | "低") {
        return Err("confidence 请填高、中或低。".into());
    }
    let (mut conclusion, mut evidence) = (false, false);
    for (_, line) in structure(&draft.body) {
        match line {
            Line::Heading(title) => match section_key(title) {
                Some("conclusion") => conclusion = true,
                Some("evidence") => evidence = true,
                _ => {}
            },
            Line::Fence | Line::Text => {}
        }
    }
    if !conclusion || !evidence {
        let missing = match (conclusion, evidence) {
            (false, false) => "「结论」和「依据」",
            (false, true) => "「结论」",
            _ => "「依据」",
        };
        return Err(format!("缺少{missing}，请补上对应的中英文小标题。"));
    }

    let (len, unit) = body_length(&draft.body);
    let limit = if unit == "字" { 600 } else { 400 };
    if len > 2 * limit {
        return Err(format!("正文超过硬上限 {} {unit}，请拆成几篇。", len - 2 * limit));
    }
    let mut warnings = Vec::new();
    if len > limit {
        warnings.push(format!("正文超过建议长度 {} {unit}，建议拆成几篇。", len - limit));
    }
    Ok(warnings)
}

pub(crate) fn body_length(body: &str) -> (usize, &'static str) {
    static HAN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{Han}&&\p{Letter}]").unwrap());
    static WORD: LazyLock<Regex> = LazyLock::new(|| {
        let run = r"[[\p{Letter}\p{Number}]--[\p{Han}&&\p{Letter}]]+";
        Regex::new(&format!("{run}(?:['’]{run})*")).unwrap()
    });
    let han = HAN.find_iter(body).count();
    let words = WORD.find_iter(body).count();
    if han >= words { (han + words, "字") } else { (words, "词") }
}

/// 双链的目标。文件名保留原写法，编号固定为 n-YYYYMMDD-NNNN。
#[derive(Debug, PartialEq, Eq)]
pub enum LinkTarget<'a> {
    File(&'a str),
    Id(&'a str),
}

#[derive(Debug, PartialEq, Eq)]
pub struct WikiLink<'a> {
    pub target: LinkTarget<'a>,
    pub label: Option<&'a str>,
    /// 目标在原文中的字节位置，不含外层方括号和显示字。
    pub target_range: Range<usize>,
}

/// 识别正文中的 [[文件名]]、[[编号]] 及带显示字的写法。
pub fn wiki_links(text: &str) -> impl Iterator<Item = WikiLink<'_>> {
    static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\[((?:[^\[\]|\r\n]|\[[^\[\]|\r\n]*\])+)(?:\|([^\]\r\n]*))?\]\]").unwrap());
    LINK.captures_iter(text).filter_map(|m| {
        let name = m.get(1)?;
        let label = m.get(2).map(|s| s.as_str());
        // 表格里竖线要转义（`[[甲\|乙]]`），那个反斜杠不是名字的
        let target = name.as_str().trim_start();
        let target = if label.is_some() { target.strip_suffix('\\').unwrap_or(target) } else { target }.trim_end();
        if target.is_empty() {
            return None;
        }
        let start = name.start() + name.len() - name.as_str().trim_start().len();
        Some(WikiLink {
            target: if super::id_parts(target).is_some() { LinkTarget::Id(target) } else { LinkTarget::File(target) },
            label,
            target_range: start..start + target.len(),
        })
    })
}

/// 正文里的代码（围栏、缩进、行内）各在哪几个字节
pub(crate) fn code(body: &str) -> Vec<Range<usize>> {
    use pulldown_cmark::{Event, Options, Parser, Tag};
    Parser::new_ext(body, Options::ENABLE_TABLES).into_offset_iter()
        .filter(|(event, _)| matches!(event, Event::Code(_) | Event::Start(Tag::CodeBlock(_)))).map(|(_, at)| at).collect()
}

/// 客户端报的模型编号：只统一写法（小写，去掉 `@渠道` 和末尾的日期），报什么记什么；没报才是 `unknown`。
/// 带空格的是显示名，大小写照旧。
pub(crate) fn model_name(raw: &str) -> String {
    let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let base = name.split_once('@').map_or(name.as_str(), |(name, _)| name.trim());
    let base = base.rsplit_once('-').filter(|(_, date)| date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit())).map_or(base, |(name, _)| name);
    let base: String = base.chars().filter(|c| !c.is_control()).take(80).collect();
    match base.as_str() {
        "" => "unknown".into(),
        shown if shown.contains(' ') => base,
        _ => base.to_ascii_lowercase(),
    }
}
