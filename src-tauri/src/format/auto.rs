//! 程序自己出计划（不用模型、不花钱）：认出标题、图题表题、参考文献、封面和声明、分区，写成 [`Draft`]。
//!
//! 宁可不认：样式之外的标题要「编号接得上 + 短句 + 加粗、字号大一截、黑体或居中」几样都对才算；
//! 差一样的不动，记进 `Draft::unsure`。把正文认成标题是最坏的错。
//!
//! 计划里按文字认段（引擎的 `paragraph_rules`），不是按段号，而且页眉、脚注、表格里的字也会被认到。
//! 所以每条规则都要回头对一遍全文：同样的字出现在别处的，这几段都不排。

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::OnceLock;

use engine_word::outline::{Outline, Para, snippet};
use engine_word::package::{Package, story_parts};
use engine_word::{NS_M, NS_W};
use regex::Regex;
use roxmltree::{Document, Node};

use super::extract::Assembled;
use super::planner::{Draft, LayoutDraft, Observation, Protect, Rule, StyleMapping, TableSkip, Unsure, anchor_at, duplex_default};

/// 标题、题注最多这么多字（不算空白）
const TITLE_CHARS: usize = 50;
const CAPTION_CHARS: usize = 60;
/// 一条正则最多写这么长（和模型写的规则同一个上限）
const PATTERN_CHARS: usize = 300;
/// 比正文大这么多（磅）算大一号
const BIGGER_PT: f64 = 1.0;
/// 参考文献条目很长，按开头这么多字认
const PREFIX_CHARS: usize = 40;

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("固定的正则"))
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

// ---------- 段落的样子 ----------

/// 一段看得见的样子（直接格式盖过样式）
#[derive(Clone, Debug, Default)]
struct Look {
    /// 引擎按文字认段时看到的字（只有 `w:t`，不含制表符和换行）
    text: String,
    /// 有字的 run 全部加粗
    bold: bool,
    /// 有字的 run 里最小的字号（磅）
    size: Option<f64>,
    /// 有字的 run 全部是黑体
    hei: bool,
    center: bool,
    /// Word 自动编号（段落上写的，或样式带的）：编号不在字里
    auto_number: bool,
}

#[derive(Clone, Default)]
struct StyleLook {
    parent: Option<String>,
    auto_number: Option<bool>,
    bold: Option<bool>,
    half_points: Option<f64>,
    font: Option<String>,
    align: Option<String>,
}

fn word<'a, 's>(n: Node<'a, 's>, name: &str) -> Option<Node<'a, 's>> {
    n.children().find(|c| c.has_tag_name((NS_W, name)))
}

fn val<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    word(n, name)?.attribute((NS_W, "val"))
}

fn flag(rpr: Node<'_, '_>, name: &str) -> Option<bool> {
    word(rpr, name).map(|b| !matches!(b.attribute((NS_W, "val")), Some("0" | "false" | "off" | "none")))
}

/// 有没有自动编号；`numId` 是 0 的是去掉编号
fn auto_number(ppr: Node<'_, '_>) -> Option<bool> {
    word(ppr, "numPr").map(|n| val(n, "numId") != Some("0"))
}

fn font_of(rpr: Node<'_, '_>) -> Option<String> {
    word(rpr, "rFonts")?.attribute((NS_W, "eastAsia")).map(str::to_string)
}

fn is_hei(font: &str) -> bool {
    ["黑体", "simhei", "heiti", "stheiti"].iter().any(|k| font.to_lowercase().contains(k))
}

struct Styles {
    by_id: HashMap<String, StyleLook>,
    default: Option<String>,
    half_points: Option<f64>,
}

impl Styles {
    fn read(pkg: &Package) -> Result<Self, String> {
        let mut out = Styles { by_id: HashMap::new(), default: None, half_points: None };
        if pkg.get("word/styles.xml").is_none() {
            return Ok(out);
        }
        let xml = pkg.get_str("word/styles.xml").map_err(|e| e.to_string())?;
        let doc = Document::parse(&xml).map_err(|e| e.to_string())?;
        out.half_points = doc.descendants().find(|n| n.has_tag_name((NS_W, "rPrDefault"))).and_then(|d| word(d, "rPr")).and_then(|r| val(r, "sz")).and_then(|v| v.parse().ok());
        for s in doc.descendants().filter(|n| n.has_tag_name((NS_W, "style"))) {
            let Some(id) = s.attribute((NS_W, "styleId")) else { continue };
            let rpr = word(s, "rPr");
            out.by_id.insert(id.to_string(), StyleLook {
                parent: val(s, "basedOn").map(str::to_string),
                auto_number: word(s, "pPr").and_then(auto_number),
                bold: rpr.and_then(|r| flag(r, "b")),
                half_points: rpr.and_then(|r| val(r, "sz")).and_then(|v| v.parse().ok()),
                font: rpr.and_then(font_of),
                align: word(s, "pPr").and_then(|p| val(p, "jc")).map(str::to_string),
            });
            if s.attribute((NS_W, "type")) == Some("paragraph") && matches!(s.attribute((NS_W, "default")), Some("1" | "true")) {
                out.default = Some(id.to_string());
            }
        }
        Ok(out)
    }

    /// 顺着「基于」往上找第一个写了的
    fn find<T>(&self, id: Option<&str>, get: impl Fn(&StyleLook) -> Option<T>) -> Option<T> {
        let mut at = id.map(str::to_string);
        for _ in 0..20 {
            let s = self.by_id.get(at.as_deref()?)?;
            if let Some(v) = get(s) {
                return Some(v);
            }
            at = s.parent.clone();
        }
        None
    }
}

/// 这一段自己的 run（不含文本框里的段落和公式）
fn own_runs<'a, 's>(n: Node<'a, 's>, out: &mut Vec<Node<'a, 's>>) {
    for c in n.children().filter(Node::is_element) {
        if c.tag_name().namespace() == Some(NS_M) || c.has_tag_name((NS_W, "txbxContent")) || c.has_tag_name((NS_W, "pPr")) {
            continue;
        }
        if c.has_tag_name((NS_W, "r")) {
            out.push(c);
        } else {
            own_runs(c, out);
        }
    }
}

fn run_text(r: Node<'_, '_>) -> String {
    r.children().filter(|c| c.has_tag_name((NS_W, "t"))).filter_map(|t| t.text()).collect()
}

fn looks(xml: &str, styles: &Styles) -> Result<Vec<Look>, String> {
    let doc = Document::parse(xml).map_err(|e| e.to_string())?;
    Ok(doc.descendants().filter(|n| n.has_tag_name((NS_W, "p"))).map(|p| {
        let ppr = word(p, "pPr");
        let style = ppr.and_then(|x| val(x, "pStyle")).or(styles.default.as_deref());
        let mut runs = Vec::new();
        own_runs(p, &mut runs);
        let mut look = Look { bold: true, hei: true, ..Look::default() };
        let mut any = false;
        for r in runs {
            let text = run_text(r);
            look.text.push_str(&text);
            if text.trim().is_empty() {
                continue;
            }
            any = true;
            let rpr = word(r, "rPr");
            let character = rpr.and_then(|x| val(x, "rStyle"));
            look.bold &= rpr.and_then(|x| flag(x, "b")).or_else(|| styles.find(character, |s| s.bold)).or_else(|| styles.find(style, |s| s.bold)).unwrap_or(false);
            look.hei &= rpr.and_then(font_of).or_else(|| styles.find(character, |s| s.font.clone())).or_else(|| styles.find(style, |s| s.font.clone())).is_some_and(|f| is_hei(&f));
            let half = rpr.and_then(|x| val(x, "sz")).and_then(|v| v.parse::<f64>().ok()).or_else(|| styles.find(character, |s| s.half_points)).or_else(|| styles.find(style, |s| s.half_points)).or(styles.half_points).unwrap_or(20.0);
            look.size = Some(look.size.map_or(half / 2.0, |x: f64| x.min(half / 2.0)));
        }
        look.bold &= any;
        look.hei &= any;
        look.center = ppr.and_then(|x| val(x, "jc")).map(str::to_string).or_else(|| styles.find(style, |s| s.align.clone())).as_deref() == Some("center");
        look.auto_number = ppr.and_then(auto_number).or_else(|| styles.find(style, |s| s.auto_number)).unwrap_or(false);
        look
    }).collect())
}

// ---------- 编号 ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Form {
    /// 第1章、第一章
    Chapter,
    /// 第一节
    Section,
    /// 1.1、1.1.1
    Dotted,
    /// 1 引言、1. 引言
    Plain,
    /// 一、
    Cjk,
    /// （一）
    CjkParen,
}

#[derive(Clone, Debug, PartialEq)]
struct Number {
    form: Form,
    parts: Vec<u32>,
}

fn cjk_number(s: &str) -> Option<u32> {
    if let Ok(n) = s.parse::<u32>() {
        return Some(n);
    }
    let digit = |c: char| "零一二三四五六七八九".chars().position(|d| d == c).map(|n| n as u32);
    let mut n = 0;
    let mut pending = None;
    for c in s.chars() {
        match c {
            '十' => n += pending.take().unwrap_or(1) * 10,
            '百' => n += pending.take().unwrap_or(1) * 100,
            _ => pending = Some(digit(c)?),
        }
    }
    Some(n + pending.unwrap_or(0)).filter(|n| *n > 0)
}

fn number_of(text: &str) -> Option<Number> {
    static CHAPTER: OnceLock<Regex> = OnceLock::new();
    static DOTTED: OnceLock<Regex> = OnceLock::new();
    static PLAIN: OnceLock<Regex> = OnceLock::new();
    static CJK: OnceLock<Regex> = OnceLock::new();
    static PAREN: OnceLock<Regex> = OnceLock::new();
    let t = text.trim();
    if let Some(c) = re(&CHAPTER, r"^第\s*([一二三四五六七八九十百零\d]+)\s*([章节])").captures(t) {
        let form = if &c[2] == "章" { Form::Chapter } else { Form::Section };
        return Some(Number { form, parts: vec![cjk_number(&c[1])?] });
    }
    if let Some(c) = re(&DOTTED, r"^(\d{1,2}(?:[.．]\d{1,2}){1,5})[.．]?\s*[^\d\s.．%％~～\-–—+×*/=]").captures(t) {
        let parts = c[1].split(['.', '．']).map(|x| x.parse().ok()).collect::<Option<Vec<u32>>>()?;
        return Some(Number { form: Form::Dotted, parts });
    }
    if let Some(c) = re(&PLAIN, r"^(\d{1,2})(?:[.．、]\s*|\s+)?([^\d\s.．、%％~～\-–—+×*/=）)年月日])").captures(t) {
        return Some(Number { form: Form::Plain, parts: vec![c[1].parse().ok()?] });
    }
    if let Some(c) = re(&CJK, r"^([一二三四五六七八九十]{1,3})\s*[、.．]").captures(t) {
        return Some(Number { form: Form::Cjk, parts: vec![cjk_number(&c[1])?] });
    }
    if let Some(c) = re(&PAREN, r"^[（(]\s*([一二三四五六七八九十]{1,3})\s*[)）]").captures(t) {
        return Some(Number { form: Form::CjkParen, parts: vec![cjk_number(&c[1])?] });
    }
    None
}

/// 全文用哪几种编号：同一种写法在不同论文里是第几级，看它上面还有哪几种
#[derive(Default)]
struct Scheme {
    chapter: bool,
    section: bool,
    dotted: bool,
    cjk: bool,
}

/// 一种编号在全文里见到的
#[derive(Default)]
struct Seen {
    count: usize,
    /// 套了标题样式、带大纲级别的
    styled: usize,
    /// 没套样式、字号大一截或居中的
    strong: usize,
    numbers: BTreeSet<Vec<u32>>,
}

impl Seen {
    /// 从头数起、至少两个
    fn runs(&self) -> bool {
        self.numbers.len() >= 2 && self.numbers.iter().any(|n| n.last() == Some(&1))
    }
}

impl Scheme {
    /// 正文里碰巧加粗的一两句（「一、核心假设」「3.5 万人参与」）不能定全篇的编号：
    /// 没套标题样式的要从头数起、不止一个；两套抢同一级时，听套了样式的、样子更像标题的、多得多的那套
    fn new(seen: &BTreeMap<Form, Seen>) -> Self {
        let none = Seen::default();
        let get = |f: Form| seen.get(&f).unwrap_or(&none);
        let used = |f: Form| get(f).styled > 0 || get(f).runs();
        let (dotted, plain, cjk, paren) = (get(Form::Dotted), get(Form::Plain), get(Form::Cjk), get(Form::CjkParen));
        let mut scheme = Scheme { chapter: used(Form::Chapter) || get(Form::Chapter).strong > 0, section: used(Form::Section) || get(Form::Section).strong > 0, dotted: used(Form::Dotted), cjk: used(Form::Cjk) };
        if scheme.cjk && (scheme.dotted || plain.styled + plain.strong > 0) {
            let arabic = (dotted.styled + plain.styled, dotted.strong + plain.strong, dotted.count + plain.styled + plain.strong);
            let chinese = (cjk.styled + paren.styled, cjk.strong + paren.strong, cjk.count + paren.count);
            let stray = |x: (usize, usize, usize), y: (usize, usize, usize)| x.0 == 0 && (y.0 > 0 || (x.1 == 0 && y.1 >= 2) || x.2 * 3 <= y.2);
            if stray(chinese, arabic) {
                scheme.cjk = false;
            } else if stray(arabic, chinese) {
                scheme.dotted = false;
            }
        }
        scheme
    }

    /// 这个编号是第几级标题；`None`：混着用，定不下来
    fn depth(&self, n: &Number) -> Option<usize> {
        let cjk = (self.cjk && !self.dotted).then_some(1 + usize::from(self.chapter) + usize::from(self.section));
        match n.form {
            Form::Chapter => self.chapter.then_some(1),
            Form::Section => self.section.then_some(2),
            Form::Dotted => (!self.cjk || self.dotted).then_some(n.parts.len()),
            Form::Plain => (!self.chapter && !self.cjk).then_some(1),
            Form::Cjk => cjk,
            Form::CjkParen => cjk.map(|d| d + 1),
        }
    }
}

// ---------- 认得的标题 ----------

fn is_abstract(key: &str) -> bool {
    matches!(key.to_lowercase().as_str(), "摘要" | "中文摘要" | "内容摘要" | "内容提要" | "英文摘要" | "abstract")
}

fn is_contents(key: &str) -> bool {
    matches!(key.to_lowercase().as_str(), "目录" | "目次" | "contents" | "tableofcontents")
}

/// 「参考文献」，前面可以有编号（「6 参考文献」「第7章 参考文献」），后面可以跟英文
fn is_references(key: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"(?i)^(?:第[一二三四五六七八九十\d]{1,3}章|[一二三四五六七八九十\d]{1,3}[、.．]?)?(?:(?:主要)?参考文献(?:[（(]?(?:references|bibliography)[)）]?)?|references|bibliography)$").is_match(key)
}

/// 参考文献后面别的部分的标题：附录 A、攻读学位期间的成果、简历
fn is_back_title(key: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    key.chars().count() <= TITLE_CHARS && re(&RE, r"^附录(?:[A-Za-zＡ-Ｚａ-ｚ\d一二三四五六七八九十：:]|$)|^(?:攻读.{0,12}学位|在学|在校|在读|在籍).{0,4}期间|^(?:个人|作者)?(?:简历|简介)|^(?:主要)?(?:科研|研究)成果|^(?:已)?发表.{0,8}论文").is_match(key)
}

fn is_opening(key: &str) -> bool {
    matches!(key.to_lowercase().as_str(), "引言" | "绪论" | "导论" | "导言" | "绪言" | "introduction")
}

/// 不带编号、整段就是它的一级标题
fn is_known_title(key: &str) -> bool {
    is_abstract(key) || is_references(key) || is_opening(key)
        || matches!(key.to_lowercase().as_str(), "前言" | "结论" | "结语" | "致谢" | "谢辞" | "后记" | "附录" | "acknowledgements" | "acknowledgments" | "conclusion")
}

/// 原创性声明、版权使用授权书这类的标题
fn is_statement(key: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    key.chars().count() <= 30 && re(&RE, r"(原创性?|独创性?|诚信|版权|使用授权|授权使用).{0,12}(声明|授权书?|承诺书?|说明)$|^(?:学位)?(?:论文)?(?:使用)?(?:声明|承诺书|授权书|诚信承诺)$").is_match(key)
}

/// 封面上才有的字
fn is_cover_line(key: &str) -> bool {
    key.chars().count() <= 40 && ["学号", "姓名", "学生：", "指导教师", "导师", "专业：", "学院：", "毕业论文", "学位论文", "毕业设计", "本科论文", "硕士论文", "博士论文"].iter().any(|k| key.contains(k))
}

pub(super) fn heading_level(style: &str) -> Option<usize> {
    style.to_lowercase().strip_prefix("heading ").and_then(|n| n.trim().parse().ok())
}

pub(super) fn is_toc(p: &Para) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let style = p.style.to_lowercase();
    // 手打的目录条目：点线或制表符后面跟着页码。表格里的「合计⇥100」、公式不是
    style.starts_with("toc ") || style == "table of figures"
        || (!p.in_table && !p.in_textbox && !p.math && p.chars() <= CAPTION_CHARS && re(&RE, r"(?:[.．…·]{2,}|\t)\s*[\dIVXivxⅠ-Ⅻⅰ-ⅻ]+\s*$").is_match(&p.text))
}

/// 短的「第几章」足以划分范围，即使没有字号、加粗等套标题样式的依据。
pub(super) fn chapter_boundary(p: &Para) -> bool {
    !p.in_table && !p.in_textbox && !is_toc(p) && title_like(p, TITLE_CHARS)
        && number_of(&p.text).is_some_and(|n| n.form == Form::Chapter)
}

/// 声明页的段（从声明的标题起，到下一个别的标题为止），即使和正文同节也护住。
/// 致谢、附录照规范排
pub(super) fn statement_pages(o: &Outline, heading: impl Fn(&Para) -> bool) -> BTreeSet<usize> {
    let mut inside = false;
    let mut out = BTreeSet::new();
    for p in &o.paragraphs {
        if !p.in_table && !p.in_textbox && !p.is_empty() {
            let key = squash(&p.text);
            inside = is_statement(&key) || (inside && !is_known_title(&key) && !is_back_title(&key) && !heading(p) && !chapter_boundary(p));
        }
        if inside {
            out.insert(p.index);
        }
    }
    out
}

/// 像标题的一行：不长、不是一句话
fn title_like(p: &Para, max: usize) -> bool {
    let t = p.text.trim();
    let n = p.chars();
    n > 0 && n <= max && !t.contains(['。', '；']) && !t.ends_with(['，', ',', '、', '：', ':', ';', '？', '?', '！', '!', '…'])
}

/// 像正文的一段
fn body_like(p: &Para) -> bool {
    let n = p.chars();
    n >= 40 || (n >= 10 && p.text.trim_end().ends_with('。'))
}

// ---------- 出计划 ----------

pub(super) struct Auto<'a> {
    o: &'a Outline,
    looks: Vec<Look>,
    /// 正文的字号（磅）、是不是黑体：长段落里最多的那种
    body_size: f64,
    body_hei: bool,
    /// 段号 → 排成什么
    roles: BTreeMap<usize, &'static str>,
    unsure: BTreeMap<usize, String>,
    observations: Vec<Observation>,
    protect: Vec<Protect>,
    style_map: Vec<StyleMapping>,
}

/// 加粗、黑体、居中、字号（半磅）
type Shape = (bool, bool, bool, i64);

const HEADINGS: [&str; 4] = ["heading 1", "heading 2", "heading 3", "heading 4"];

impl<'a> Auto<'a> {
    pub(super) fn new(pkg: &Package, o: &'a Outline) -> Result<Self, String> {
        let styles = Styles::read(pkg)?;
        let xml = pkg.get_str("word/document.xml").map_err(|e| e.to_string())?;
        let mut looks = looks(&xml, &styles)?;
        if looks.len() != o.paragraphs.len() {
            // 段落对不上号：不看样子，只认样式和文字
            looks = o.paragraphs.iter().map(|p| Look { text: p.text.clone(), ..Look::default() }).collect();
        }
        let mut sizes: BTreeMap<(i64, bool), usize> = BTreeMap::new();
        for (p, l) in o.paragraphs.iter().zip(&looks) {
            if !p.in_table && !p.in_textbox && body_like(p) && let Some(s) = l.size {
                *sizes.entry(((s * 2.0) as i64, l.hei)).or_default() += p.chars();
            }
        }
        let (body_size, body_hei) = sizes.into_iter().max_by_key(|x| x.1).map_or((12.0, false), |((s, hei), _)| (s as f64 / 2.0, hei));
        // 成品再排时，先还原角色再认分区、声明和没把握的标题。
        let style_map = o.styles.iter().filter_map(|s| {
            let role = super::protected::role(&s.id, &s.name)?;
            Some(StyleMapping { from: s.name.clone(), to: role.into(), reason: "沿用上次排版的角色".into(), enabled: true })
        }).collect();
        Ok(Auto { o, looks, body_size, body_hei, roles: BTreeMap::new(), unsure: BTreeMap::new(), observations: Vec::new(), protect: Vec::new(), style_map })
    }

    /// 正文里能看的段：不在表格、文本框里，不空，不是目录条目
    fn flow(&self) -> impl Iterator<Item = &'a Para> + use<'a> {
        self.o.paragraphs.iter().filter(|p| !p.in_table && !p.in_textbox && !p.is_empty() && !is_toc(p))
    }

    fn look(&self, p: &Para) -> &Look {
        &self.looks[p.index - 1]
    }

    /// 样子像标题：加粗、大一号、正文不是黑体而它是黑体，几样有一样
    fn stands_out(&self, p: &Para) -> bool {
        let l = self.look(p);
        l.bold || l.size.is_some_and(|s| s >= self.body_size + BIGGER_PT) || (l.hei && !self.body_hei)
    }

    /// 字号大一截或居中：正文里加粗的小点做不到，章标题常这样
    fn strong(&self, p: &Para) -> bool {
        let l = self.look(p);
        l.center || l.size.is_some_and(|s| s >= self.body_size + BIGGER_PT)
    }

    fn shape(&self, p: &Para) -> Shape {
        let l = self.look(p);
        (l.bold, l.hei, l.center, (l.size.unwrap_or(0.0) * 2.0) as i64)
    }

    fn protected(&self, section: usize) -> bool {
        self.protect.iter().any(|x| x.section == section)
    }

    fn doubt(&mut self, p: &Para, reason: &str) {
        self.roles.remove(&p.index);
        self.unsure.entry(p.index).or_insert_with(|| reason.to_string());
    }

    /// 现在（排完以后）这一段是第几级标题
    fn level(&self, p: &Para) -> Option<usize> {
        let mapped = self.style_map.iter().find(|m| m.from.eq_ignore_ascii_case(&p.style)).map(|m| m.to.as_str());
        heading_level(self.roles.get(&p.index).copied().or(mapped).unwrap_or(&p.style))
    }

    /// 首个一级标题可能只是题名。先看它周围的原稿，返回封面末段和边界是否明确。
    pub(super) fn numbered_cover(&self) -> Option<(usize, bool)> {
        let o = self.o;
        let mut flow = self.flow();
        let title = flow.find(|p| heading_level(&p.style).is_some() || is_abstract(&squash(&p.text))
            || chapter_boundary(p) || body_like(p))?;
        let key = squash(&title.text);
        if !self.look(title).auto_number || title.section != 1 || self.level(title) != Some(1) || is_known_title(&key)
            || is_contents(&key) || chapter_boundary(title) || number_of(&title.text).is_some() || body_like(title) {
            return None;
        }
        let next = flow.find(|p| p.section > title.section || is_abstract(&squash(&p.text)) || is_opening(&squash(&p.text))
            || heading_level(&p.style).is_some() || chapter_boundary(p) || body_like(p));
        let end = if next.is_some_and(|p| p.section > title.section) {
            o.paragraphs.iter().take_while(|p| p.section == title.section).count()
        } else {
            next.map_or(o.paragraphs.len(), |p| p.index - 1)
        };
        let prefix = &o.paragraphs[..end];
        let table = prefix.iter().any(|p| p.in_table && !p.is_empty());
        let labelled = prefix.iter().any(|p| is_cover_line(&squash(&p.text)));
        let separate = o.sections.len() > 1 && next.is_none_or(|p| p.section > 1);
        let abstract_next = next.is_some_and(|p| is_abstract(&squash(&p.text)));
        // 仅凭首段的自动编号和紧随的长正文，不能把普通第一章判成封面。
        if !table && !labelled && !separate && !abstract_next && next.is_some_and(body_like) { return None }
        let certain = separate || abstract_next || ((labelled || table) && next.is_some_and(chapter_boundary));
        Some((end, certain))
    }

    /// 摘要从哪段起，前面是不是真的有封面
    pub(super) fn front(&self, cover_end: usize) -> Option<(usize, bool)> {
        let at = self.flow().find(|p| is_abstract(&squash(&p.text)))?;
        let before: Vec<&Para> = self.flow().take_while(|p| p.index < at.index).filter(|p| p.index > cover_end).collect();
        // 有的论文只在文末附英文摘要，不能把前面的正文当成封面。
        if before.iter().any(|p| {
            let key = squash(&p.text);
            chapter_boundary(p) || is_opening(&key) || (number_of(&p.text).is_some() && (self.level(p) == Some(1) || self.strong(p)))
                || (self.level(p) == Some(1) && self.look(p).auto_number && !is_known_title(&key) && !is_contents(&key))
        }) {
            return None;
        }
        // 学号、导师常排在表格里
        let labelled = self.o.paragraphs.iter().take(at.index - 1).any(|p| is_statement(&squash(&p.text)) || is_cover_line(&squash(&p.text)));
        let cover = cover_end > 0 || labelled || before.iter().any(|p| p.section < at.section) || before.len() >= 4;
        // 摘要上面只有论文题目：题目和摘要在同一页，前置部分从题目起
        Some((if cover { at.index } else { before.first().map_or(at.index, |p| p.index) }, cover))
    }

    fn protect_sections(&mut self, front: Option<(usize, bool)>, cover_end: usize) {
        for sec in &self.o.sections {
            let paras: Vec<&Para> = self.o.paragraphs.iter().filter(|p| p.section == sec.index).collect();
            let text: Vec<&Para> = paras.iter().copied().filter(|p| !p.is_empty()).collect();
            let (Some(last), false) = (paras.last(), text.is_empty()) else { continue };
            let title = |p: &&Para| {
                let key = squash(&p.text);
                is_known_title(&key) || is_back_title(&key) || is_contents(&key) || (heading_level(&p.style).is_some() && !is_statement(&key) && p.chars() > 0)
            };
            let statement = text.iter().find(|p| !p.in_table).is_some_and(|p| is_statement(&squash(&p.text)));
            let cover = last.index <= cover_end || match front {
                Some((start, true)) => last.index < start,
                Some(_) => false,
                // 没有摘要：第一节全是封面上的字才算
                None => sec.index == 1 && self.o.sections.len() > 1 && !text.iter().any(title) && !text.iter().any(|p| body_like(p) && !p.in_table) && text.iter().filter(|p| is_cover_line(&squash(&p.text))).count() >= 2,
            };
            // 整篇只有一节、没有摘要的，声明和各章在同一节里
            let chapter = |p: &&Para| chapter_boundary(p) || (self.stands_out(p) || self.look(p).center) && title_like(p, TITLE_CHARS) && number_of(&p.text).is_some();
            if cover || (statement && self.o.sections.len() > 1 && !text.iter().any(title) && !text.iter().any(chapter)) {
                self.protect.push(Protect { section: sec.index, reason: if statement { "声明" } else { "封面" }.into(), enabled: true });
            }
        }
    }

    /// 标题样式整体低了一级（章用标题 2、节用标题 3）：几级一起往上挪
    fn shift_headings(&mut self, scheme: &Scheme) {
        let used: Vec<(&Para, usize)> = self.flow().filter(|p| !self.protected(p.section)).filter_map(|p| Some((p, heading_level(&p.style)?))).collect();
        let depths: Vec<(&Para, usize, usize)> = used.iter().filter_map(|&(p, level)| {
            let depth = number_of(&p.text).and_then(|n| scheme.depth(&n)).or_else(|| is_known_title(&squash(&p.text)).then_some(1))?;
            Some((p, level, depth))
        }).collect();
        let Some(by) = depths.first().map(|x| x.1.saturating_sub(x.2)) else { return };
        let same = depths.iter().filter(|x| x.1 >= x.2 && x.1 - x.2 == by).count();
        let first = depths[0].0.index;
        let clear = by > 0 && depths.len() >= 3 && same == depths.len() && used.iter().all(|&(p, level)| level > by || p.index < first);
        if clear {
            let levels: BTreeSet<usize> = used.iter().map(|x| x.1).filter(|l| *l > by).collect();
            for l in levels.into_iter().filter(|l| l - by <= 4) {
                self.style_map.push(StyleMapping { from: format!("heading {l}"), to: HEADINGS[l - by - 1].into(), reason: format!("标题样式整体低 {by} 级"), enabled: true });
            }
            for (p, _) in used.iter().filter(|x| x.1 <= by) {
                self.doubt(p, "用了标题样式，又不是章节标题（多半是论文题目），没有动");
            }
            return;
        }
        for &(p, level, depth) in depths.iter().filter(|x| x.1 != x.2) {
            self.doubt(p, &format!("样式是 {level} 级标题，编号像 {depth} 级"));
        }
    }

    /// 自己建的样式带大纲级别：整个样式都像标题才算
    fn outline_styles(&mut self, scheme: &Scheme) {
        for s in &self.o.styles {
            if self.style_map.iter().any(|m| m.from == s.name) { continue }
            let Some(level) = s.outline_level.map(usize::from).filter(|l| *l <= 4 && heading_level(&s.name).is_none()) else { continue };
            let uses: Vec<&Para> = self.flow().filter(|p| p.style == s.name && !self.protected(p.section)).collect();
            if uses.is_empty() {
                continue;
            }
            let depth = |p: &Para| number_of(&p.text).and_then(|n| scheme.depth(&n));
            if uses.iter().all(|p| title_like(p, TITLE_CHARS) && depth(p).is_none_or(|d| d == level)) && s.in_table == 0 {
                self.style_map.push(StyleMapping { from: s.name.clone(), to: HEADINGS[level - 1].into(), reason: format!("样式的大纲级别是 {level} 级"), enabled: true });
            } else {
                for p in uses {
                    self.doubt(p, "样式带大纲级别，但不全是标题");
                }
            }
        }
    }

    /// 没用标题样式的：编号、短句、样子几样都对才算
    fn plain_headings(&mut self, scheme: &Scheme, start: usize) {
        let flow: Vec<&Para> = self.flow().collect();
        // 走到哪一章哪一节了：接得上才算
        let mut at: Vec<u32> = Vec::new();
        // 同一级认下来的第一个标题长什么样：后面同级的要一样
        let mut first_look: BTreeMap<usize, Shape> = BTreeMap::new();
        // 接不上的「1.」「一、」后面跟着数下去的是列表，数到碰巧接上章号的那一个也不算
        let mut list: Option<(Form, u32)> = None;
        // 用了标题样式的级别：同级的「4. 某某」没用样式，多半是列表。不带编号的（论文题目、「摘要」）只有一个时不算
        let mut styled: BTreeSet<usize> = flow.iter().filter(|p| number_of(&p.text).is_some() || (self.look(p).auto_number && !is_known_title(&squash(&p.text)))).filter_map(|p| self.level(p)).collect();
        let bare: Vec<usize> = flow.iter().filter(|p| p.index >= start && !is_known_title(&squash(&p.text)) && !is_statement(&squash(&p.text))).filter_map(|p| self.level(p)).collect();
        styled.extend(bare.iter().copied().filter(|l| bare.iter().filter(|x| *x == l).count() >= 2));
        let witnesses = self.witnesses(&flow, scheme);
        let styled_chapter = flow.iter().any(|p| {
            let key = squash(&p.text);
            self.level(p) == Some(1) && !is_statement(&key) && !is_abstract(&key) && !is_contents(&key) && !is_references(&key)
        });
        let mut references = false;
        let mut in_abstract = false;
        for (i, &p) in flow.iter().enumerate() {
            let key = squash(&p.text);
            let number = number_of(&p.text);
            let depth = number.as_ref().and_then(|n| scheme.depth(n));
            if let Some(level) = self.level(p) {
                if let (Some(n), Some(d)) = (&number, depth) && d == level {
                    advance(&mut at, d, n);
                }
                references = is_references(&key) || (references && level > 1);
                in_abstract = is_abstract(&key);
                continue;
            }
            references &= !ends_references(p, &key);
            in_abstract &= !is_keywords(&key);
            if self.protected(p.section) || p.index < start || p.figure || p.math || self.unsure.contains_key(&p.index) || !title_like(p, TITLE_CHARS) || p.style.eq_ignore_ascii_case("caption") || p.style.eq_ignore_ascii_case("bibliography") {
                continue;
            }
            let look = self.look(p).clone();
            if is_known_title(&key) {
                if self.stands_out(p) || look.center {
                    self.roles.insert(p.index, HEADINGS[0]);
                    references = is_references(&key);
                    in_abstract = is_abstract(&key);
                    if let Some(n) = number.as_ref().filter(|_| depth == Some(1)) {
                        advance(&mut at, 1, n);
                    }
                } else {
                    self.doubt(p, "整段就是一级标题的字，但样子和正文一样");
                }
                continue;
            }
            if references {
                // 「1. 作者. 题名」是文献条目，不是标题
                continue;
            }
            // 段落自己写了大纲级别
            if let Some(level) = p.outline_level.map(usize::from) {
                if level <= 4 && depth.is_none_or(|d| d == level) {
                    self.roles.insert(p.index, HEADINGS[level - 1]);
                    if let Some(n) = &number {
                        advance(&mut at, level, n);
                    }
                } else {
                    self.doubt(p, "段落的大纲级别和编号对不上");
                }
                continue;
            }
            let Some(number) = number else {
                if look.bold && look.size.is_some_and(|s| s >= self.body_size + BIGGER_PT) && !is_contents(&key) && !is_statement(&key) && caption_start(&p.text).is_none() {
                    self.doubt(p, "加粗、字号也大，没有编号，看不出是第几级标题");
                } else if p.numbered && look.bold {
                    self.doubt(p, "加粗的自动编号短句，可能是标题");
                }
                continue;
            };
            let shape = self.shape(p);
            let loose = matches!(number.form, Form::Plain | Form::Cjk | Form::CjkParen);
            let n = *number.parts.last().unwrap_or(&0);
            // 列表：前后也是同一种编号的短句。全加粗的小点挨着数下去、一个样子的也是
            let listed = [i.checked_sub(1), Some(i + 1)].into_iter().flatten().filter_map(|j| flow.get(j)).any(|q| {
                self.level(q).is_none()
                    && number_of(&q.text).is_some_and(|m| m.form == number.form && (!self.stands_out(q) || (loose && self.shape(q) == shape && m.parts.last().is_some_and(|m| m.abs_diff(n) == 1))))
            });
            let out = self.stands_out(p) || (look.center && depth == Some(1));
            let Some(depth) = depth.filter(|d| *d <= 4) else {
                if out {
                    self.doubt(p, "像标题，但编号混着用，看不出是第几级");
                }
                continue;
            };
            let follows = follows(&at, depth, &number);
            let counting = loose && list.is_some_and(|(form, last)| form == number.form && n == last + 1);
            // 只是加粗、和正文一样大的「1.」「一、」，正文里的小点也长这样：要有旁证（下一个带编号的标题就是「1.1」也算）
            let next = || flow[i + 1..].iter().filter(|q| self.level(q).is_some() || self.stands_out(q)).find_map(|q| number_of(&q.text));
            let vouched = !loose || self.strong(p) || first_look.contains_key(&depth)
                || (!in_abstract && (is_opening(&bare_title(&key)) || witnesses.contains(&(depth, number.form, shape))
                    || (number.form == Form::Plain && next().is_some_and(|m| m.form == Form::Dotted && m.parts == [n, 1]))));
            let same = first_look.get(&depth).is_none_or(|x| *x == shape);
            let styled_here = styled.contains(&depth) || (depth == 1 && styled_chapter && !self.strong(p));
            if out && !listed && follows && !counting && same && vouched && !(loose && styled_here) {
                first_look.entry(depth).or_insert(shape);
                self.roles.insert(p.index, HEADINGS[depth - 1]);
                advance(&mut at, depth, &number);
                continue;
            }
            if loose {
                list = Some((number.form, n));
            }
            if out {
                self.doubt(p, if listed || counting { "带编号的短句挨在一起，可能是列表" } else if !follows { "像标题，但编号和前面接不上" } else if !same { "像标题，但样子和前面同级的标题不一样" } else if !vouched { "只是加粗，可能是标题，也可能是正文里的小点" } else { "像标题，但同级的标题都用了标题样式，它没有" });
            } else if !listed && follows && matches!(number.form, Form::Chapter | Form::Section | Form::Dotted) {
                self.doubt(p, "编号像标题，但样子和正文一样");
                advance(&mut at, depth, &number);
            }
        }
    }

    /// 只靠加粗、黑体的「1.」「一、」凭什么算标题（级别, 编号写法, 样子）：
    /// 一级的「一、」，和「参考文献」「致谢」这类标题一个样子，全文又只从头数了一回、没有更像章标题的；再往下的，不止一章里从头数起
    fn witnesses(&self, flow: &[&Para], scheme: &Scheme) -> BTreeSet<(usize, Form, Shape)> {
        let titles: BTreeSet<Shape> = flow.iter().filter(|p| is_known_title(&squash(&p.text)) && self.stands_out(p)).map(|p| self.shape(p)).collect();
        let mut firsts: BTreeMap<(usize, Form, Shape), Vec<usize>> = BTreeMap::new();
        let mut chapter = 0;
        let mut strong = false;
        for p in flow {
            let number = number_of(&p.text).filter(|_| title_like(p, TITLE_CHARS));
            let depth = number.as_ref().and_then(|n| scheme.depth(n));
            let big = self.level(p).is_none() && depth == Some(1) && self.strong(p);
            strong |= big;
            chapter += usize::from(big || self.level(p) == Some(1));
            if let (Some(n), Some(d)) = (number, depth) && n.parts.last() == Some(&1) && self.level(p).is_none() && self.stands_out(p) {
                firsts.entry((d, n.form, self.shape(p))).or_default().push(chapter);
            }
        }
        firsts.into_iter().filter(|((depth, form, shape), at)| if *depth == 1 { *form == Form::Cjk && !strong && at.len() == 1 && titles.contains(shape) } else { at.iter().collect::<BTreeSet<_>>().len() >= 2 }).map(|x| x.0).collect()
    }

    fn captions(&mut self) {
        let all = &self.o.paragraphs;
        // 前后最近的有东西的段（隔着空段也算挨着）
        let near = |i: usize, step: isize| {
            let mut j = i as isize + step;
            while let Some(p) = usize::try_from(j).ok().and_then(|j| all.get(j)) {
                if !p.is_empty() {
                    return Some(p);
                }
                j += step;
            }
            None
        };
        let mut found = Vec::new();
        for p in self.flow() {
            let Some(clean) = caption_start(&p.text) else { continue };
            if self.protected(p.section) || self.level(p).is_some() || p.style.eq_ignore_ascii_case("caption") || p.figure || p.chars() > CAPTION_CHARS || p.text.contains('。') || p.text.trim().ends_with(['，', '；', '：', ':']) {
                continue;
            }
            let i = p.index - 1;
            let beside = |q: Option<&Para>| q.is_some_and(|q| q.figure || q.in_table || caption_start(&q.text) == Some(true));
            let beside = beside(near(i, -1)) || beside(near(i, 1));
            let center = self.look(p).center;
            let talk = is_talk(&p.text);
            found.push((p, center, !talk && if clean { beside || center } else { beside && center }));
        }
        // 同一个编号有居中的，没居中的那段多半是在说这张图
        let centered: BTreeSet<String> = found.iter().filter(|x| x.1 && x.2).filter_map(|x| caption_number(&x.0.text)).collect();
        for (p, center, sure) in found {
            let sure = sure && (center || caption_number(&p.text).is_none_or(|n| !centered.contains(&n)));
            if sure {
                self.unsure.remove(&p.index);
                self.roles.insert(p.index, "caption");
            } else {
                self.doubt(p, "开头像图题、表题，但也可能是正文里在说这张图表");
            }
        }
    }

    fn references(&mut self) {
        static ENTRY: OnceLock<Regex> = OnceLock::new();
        static YEAR: OnceLock<Regex> = OnceLock::new();
        static BRACKET: OnceLock<Regex> = OnceLock::new();
        let bracket = re(&BRACKET, r"^\s*[\[［【]\s*\d+");
        let entry = re(&ENTRY, r"^\s*(?:[\[［【]\s*\d+\s*[\]］】]|\d{1,3}[.．、]\s*\S)");
        let year = re(&YEAR, r"(?:19|20)\d{2}");
        let is_entry = |p: &Para| entry.is_match(&p.text) || (year.is_match(&p.text) && (p.numbered || p.chars() >= 20));
        let mut inside = false;
        let mut section = 0;
        let mut region: Vec<&Para> = Vec::new();
        for p in self.flow() {
            // 换了一节、又不带文献编号的，是别的部分了
            inside &= p.section == section || bracket.is_match(&p.text) || p.style.eq_ignore_ascii_case("bibliography");
            section = p.section;
            if let Some(level) = self.level(p) {
                inside = is_references(&squash(&p.text)) || (inside && level > 1);
            } else if is_statement(&squash(&p.text)) || is_known_title(&squash(&p.text)) || ends_references(p, &squash(&p.text)) {
                inside = false;
            } else if inside && !self.protected(p.section) {
                region.push(p);
            }
        }
        let loose: Vec<&Para> = region.into_iter().filter(|p| !p.style.eq_ignore_ascii_case("bibliography")).collect();
        for p in loose {
            if is_entry(p) {
                self.unsure.remove(&p.index);
                self.roles.insert(p.index, "bibliography");
            } else {
                self.doubt(p, "在参考文献里，但不像一条文献");
            }
        }
    }

    /// 粘贴来的、别的正文样式归到正文
    fn body_styles(&mut self) {
        static BODY: OnceLock<Regex> = OnceLock::new();
        static OTHER: OnceLock<Regex> = OnceLock::new();
        let body = re(&BODY, r"(?i)^(normal \(web\)|body text.*|plain text|first paragraph|compact|[ps]\d+|(?:论文)?正文(?:文本)?(?:首行)?(?:缩进)?\s*\d*)$");
        let other = re(&OTHER, r"(?i)quote|引用|引文|code|代码|note|注|abstract|摘要|title|标题|题|list|列表|toc|目录|header|footer|页眉|页脚|封面|caption|bibliography|文献|date|签名|公式|equation|figure|table|图|表");
        let total: usize = self.flow().filter(|p| body_like(p)).map(Para::chars).sum();
        for s in &self.o.styles {
            if s.name.eq_ignore_ascii_case(&self.o.default_style) || s.name.eq_ignore_ascii_case("normal") || heading_level(&s.name).is_some() || self.style_map.iter().any(|m| m.from == s.name) {
                continue;
            }
            let uses: Vec<&Para> = self.flow().filter(|p| p.style == s.name && !self.protected(p.section) && !self.roles.contains_key(&p.index)).collect();
            let bodies: Vec<&&Para> = uses.iter().filter(|p| body_like(p)).collect();
            let known = body.is_match(&s.name);
            if other.is_match(&s.name) || (!known && bodies.is_empty()) {
                continue;
            }
            let chars: usize = bodies.iter().map(|p| p.chars()).sum();
            // 名字看不出来的样式：大半是正文、又占了全文不小的一块才算
            // 样式一改全文都改，表格里也用着的不动
            if s.in_table == 0 && ((known && !uses.is_empty()) || (bodies.len() * 10 >= uses.len() * 6 && chars * 10 >= total * 3)) {
                self.style_map.push(StyleMapping { from: s.name.clone(), to: "normal".into(), reason: "这个样式的段落是正文".into(), enabled: true });
            } else if !uses.is_empty() {
                self.observations.push(Observation { text: if s.in_table > 0 { format!("样式「{}」的 {} 段像正文，表格里也用着，没有动", s.name, uses.len()) } else { format!("样式「{}」的 {} 段不像标题，也看不出是不是正文，没有动", s.name, uses.len()) }, paragraphs: uses.iter().take(8).map(|p| p.index).collect() });
            }
        }
    }

    /// 目录、摘要后面的第一章。找到第一章就停：再往后的「合计⇥100」、文末的英文摘要不算数
    fn body_start(&self, start: usize) -> Option<usize> {
        let mut preface = None;
        for p in self.o.paragraphs.iter().filter(|p| p.index > start && !p.in_table && !p.in_textbox) {
            let key = squash(&p.text);
            if is_toc(p) || is_contents(&key) || is_abstract(&key) {
                preface = None;
                continue;
            }
            if p.chars() == 0 || (self.level(p) != Some(1) && !chapter_boundary(p)) || self.protected(p.section) || is_statement(&key) || is_references(&key) {
                continue;
            }
            if key == "前言" {
                preface.get_or_insert(p.index);
            } else if is_opening(&key) || number_of(&p.text).is_some() || (self.look(p).auto_number && !is_known_title(&key)) {
                return preface.or(Some(p.index));
            }
        }
        preface
    }

    fn back_start(&self, body: usize) -> Option<usize> {
        let title = |p: &&Para| is_statement(&squash(&p.text)) && (self.protected(p.section) || self.level(p).is_some() || self.stands_out(p) || self.look(p).center);
        let at = self.flow().filter(|p| p.index > body).find(title)?.index;
        // 声明后面还有别的部分（致谢、附录），从这里断开会把那些的页眉也去掉
        self.flow().filter(|p| p.index > at).all(|p| title(&p) || (self.level(p).is_none() && !chapter_boundary(p) && !is_back_title(&squash(&p.text)) && !is_known_title(&squash(&p.text)))).then_some(at)
    }

    /// 把「哪几段是什么」写成按文字认的规则，回头对一遍全文，会认错别处的不写
    fn rules(&mut self, pkg: &Package) -> Result<Vec<Rule>, String> {
        let mut elsewhere: Vec<String> = Vec::new();
        for part in story_parts(pkg).into_iter().filter(|p| p != "word/document.xml" && !p.ends_with("comments.xml")) {
            let xml = pkg.get_str(&part).map_err(|e| e.to_string())?;
            let doc = Document::parse(&xml).map_err(|e| e.to_string())?;
            elsewhere.extend(doc.descendants().filter(|n| n.has_tag_name((NS_W, "p"))).map(|p| {
                let mut runs = Vec::new();
                own_runs(p, &mut runs);
                runs.into_iter().map(run_text).collect::<String>()
            }));
        }
        let mut groups: BTreeMap<&'static str, Vec<(String, Vec<usize>)>> = BTreeMap::new();
        let mut done: BTreeSet<usize> = BTreeSet::new();
        for (&n, &role) in self.roles.clone().iter() {
            if done.contains(&n) {
                continue;
            }
            let p = &self.o.paragraphs[n - 1];
            let one = one_pattern(&p.text, role == "bibliography");
            let whole = Regex::new(&format!("^(?:{one})")).map_err(|e| e.to_string())?;
            let hits: Vec<usize> = self.o.paragraphs.iter().filter(|q| !self.protected(q.section) && whole.is_match(self.looks[q.index - 1].text.trim())).map(|q| q.index).collect();
            // 引擎看到的字和结构里的字都要认得出这一段
            let ok = hits.contains(&n) && whole.is_match(p.text.trim())
                && hits.iter().all(|h| self.roles.get(h) == Some(&role) || self.o.paragraphs[h - 1].style.eq_ignore_ascii_case(role))
                && !elsewhere.iter().any(|t| whole.is_match(t.trim()));
            if ok {
                done.extend(&hits);
                groups.entry(role).or_default().push((one, hits));
            } else {
                self.doubt(p, "同样的字还出现在别处（目录、页眉、正文），按文字分不开");
            }
        }
        let mut out = Vec::new();
        for (role, list) in groups {
            let reason = match role {
                "caption" => "图题、表题",
                "bibliography" => "参考文献条目",
                _ => "没用标题样式的标题",
            };
            let mut line = String::new();
            let mut flush = |line: &mut String| {
                if !line.is_empty() {
                    out.push(Rule { pattern: format!("^(?:{line})"), max_chars: 0, style: role.into(), reason: reason.into(), enabled: true });
                    line.clear();
                }
            };
            for (one, _) in list {
                if line.chars().count() + one.chars().count() + 8 > PATTERN_CHARS {
                    flush(&mut line);
                }
                if !line.is_empty() {
                    line.push('|');
                }
                line.push_str(&one);
            }
            flush(&mut line);
        }
        Ok(out)
    }
}

fn caption_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"^(?:续?[图表]|附[图表]|Figure|Fig\.|Table|Tab\.)\s*[A-Z]?\d+(?:[.．\-－–—]\d+)*")
}

/// 「图 2.1」这样的开头，去掉空白
fn caption_number(text: &str) -> Option<String> {
    caption_re().find(text.trim()).map(|m| squash(m.as_str()))
}

/// 「表 2.1 展示了……」：在说这张图表，不是题名
fn is_talk(text: &str) -> bool {
    let t = text.trim();
    let rest = caption_re().find(t).map_or("", |m| t[m.end()..].trim_start());
    ["展示", "显示", "给出", "列出", "列示", "报告", "呈现", "说明", "表明", "反映", "描述", "汇总", "总结", "是", "为", "中", "可见", "可知", "所示", "和", "与", "、", "至", "shows", "presents", "reports", "lists", "is ", "and "].iter().any(|v| rest.starts_with(v))
}

/// 图题、表题的开头：编号后面隔着空白、冒号的是 `Some(true)`，直接接字的是 `Some(false)`
fn caption_start(text: &str) -> Option<bool> {
    let t = text.trim();
    let m = caption_re().find(t)?;
    let rest = &t[m.end()..];
    Some(rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace() || matches!(c, '：' | ':' | '.' | '．')))
}

/// 一段的字写成正则：空白处换成 `\s*`（制表符引擎看不到）。很长的只取开头
fn one_pattern(text: &str, prefix: bool) -> String {
    let t = text.trim();
    let cut: String = if prefix { t.chars().take(PREFIX_CHARS).collect() } else { t.to_string() };
    let words: Vec<String> = cut.split_whitespace().map(regex::escape).collect();
    let mut s = words.join(r"\s*");
    if !prefix || cut.chars().count() == t.chars().count() {
        s.push('$');
    }
    s
}

/// 参考文献到这一段为止：附录、成果、简历这类，不看样子（停早了只是不排）
fn ends_references(p: &Para, key: &str) -> bool {
    is_back_title(key) && title_like(p, TITLE_CHARS)
}

fn is_keywords(key: &str) -> bool {
    let k = key.to_lowercase();
    k.starts_with("关键词") || k.starts_with("关键字") || k.starts_with("keyword")
}

/// 去掉编号的标题
fn bare_title(key: &str) -> String {
    key.trim_start_matches(|c: char| c.is_ascii_digit() || "一二三四五六七八九十第章、.．".contains(c)).to_string()
}

/// 编号接不接得上前面的
fn follows(at: &[u32], depth: usize, n: &Number) -> bool {
    let last = *n.parts.last().unwrap_or(&0);
    let next = at.get(depth - 1).map_or(1, |x| x + 1);
    if n.form == Form::Dotted {
        let parents = &n.parts[..depth - 1];
        // 上一级的编号要就是现在这一章、这一节；上一级没有编号（或没认出来）时不认
        return at.len() >= depth - 1 && at[..depth - 1] == *parents && last == next;
    }
    last == next && at.len() + 1 >= depth
}

fn advance(at: &mut Vec<u32>, depth: usize, n: &Number) {
    if n.form == Form::Dotted {
        *at = n.parts.clone();
    } else {
        at.resize(depth, 1);
        at[depth - 1] = *n.parts.last().unwrap_or(&1);
    }
}

fn has_toc(pkg: &Package, o: &Outline) -> bool {
    o.paragraphs.iter().any(|p| p.style.to_lowercase().starts_with("toc ") && p.chars() > 0)
        || pkg.get_str("word/document.xml").is_ok_and(|x| x.contains(" TOC "))
}

/// 给一篇论文出计划。只看文件和规范，同样的输入出同样的计划
pub fn draft(pkg: &Package, o: &Outline, assembled: &Assembled) -> Result<Draft, String> {
    let mut a = Auto::new(pkg, o)?;
    let cover = a.numbered_cover();
    let end = cover.map_or(0, |c| c.0);
    let front = a.front(end);
    a.protect_sections(front, end);
    let start = front.map_or(end, |f| f.0.max(end));
    let mut seen: BTreeMap<Form, Seen> = BTreeMap::new();
    for p in a.flow().filter(|p| p.index >= start && !a.protected(p.section)) {
        let styled = heading_level(&p.style).is_some() || p.outline_level.is_some();
        if (styled || a.stands_out(p) || a.look(p).center)
            && title_like(p, TITLE_CHARS)
            && let Some(n) = number_of(&p.text)
        {
            let x = seen.entry(n.form).or_default();
            x.count += 1;
            x.styled += usize::from(styled);
            x.strong += usize::from(!styled && a.strong(p));
            x.numbers.insert(n.parts);
        }
    }
    let scheme = Scheme::new(&seen);
    a.shift_headings(&scheme);
    a.outline_styles(&scheme);
    a.plain_headings(&scheme, start);
    a.captions();
    a.references();
    a.body_styles();
    for p in a.flow().filter(|p| a.level(p).is_some() && p.chars() > 80 && p.text.contains('。')).collect::<Vec<_>>() {
        a.doubt(p, "用了标题样式，但像一段正文");
    }

    let body = if cover.is_some_and(|c| !c.1) && front.is_none() {
        a.observations.push(Observation { text: "封面题目和第一章无法区分，保留原分区和目录位置".into(), paragraphs: vec![end] });
        None
    } else {
        a.body_start(start)
    };
    let back = body.and_then(|b| a.back_start(b));
    let rules = a.rules(pkg)?;
    let anchor = |n: Option<usize>| n.and_then(|n| anchor_at(o, n).ok());
    // 前置部分排在正文后面（没有目录、摘要放最后）的不分区
    let front_start = front.map(|f| f.0).filter(|f| body.is_none_or(|b| *f < b));
    let st = &assembled.spec.structure;
    if st.needs_zones() && body.is_none() {
        a.observations.push(Observation { text: "没有认出正文从哪一章开始，页眉、页码没有分区".into(), paragraphs: Vec::new() });
    }
    if back.is_none() && let Some(b) = body && let Some(p) = a.flow().find(|p| p.index > b && !a.protected(p.section) && is_statement(&squash(&p.text)) && (a.stands_out(p) || a.look(p).center || a.level(p).is_some())) {
        a.observations.push(Observation { text: "声明后面还有别的章节，保留原分区，排完核对页眉页码".into(), paragraphs: vec![p.index] });
    }
    // 封面、声明里的表格不排三线表
    let statements = statement_pages(o, |p| a.level(p).is_some());
    let skip_tables = o.table_list.iter().filter(|t| !a.protected(t.section)).filter_map(|t| {
        let cover = t.paragraph <= end || front.is_some_and(|(f, cover)| cover && t.paragraph < f);
        let reason = if cover { "封面里的表格" } else if statements.contains(&t.paragraph) { "声明里的表格" } else { return None };
        Some(TableSkip { table: t.index, reason: reason.into(), enabled: true })
    }).collect();
    let (duplex, duplex_note) = duplex_default(o, st);
    let toc_at = (st.toc.is_some() && !has_toc(pkg, o)).then(|| anchor(body)).flatten();
    let unsure = a.unsure.iter().filter(|(_, r)| !r.is_empty()).map(|(&n, reason)| Unsure { paragraph: n, text: snippet(&o.paragraphs[n - 1].text, 16), reason: reason.clone() }).collect();
    Ok(Draft {
        summary: "程序自动认的角色和分区".into(),
        style_map: a.style_map,
        paragraph_rules: rules,
        protect_sections: a.protect,
        layout: LayoutDraft { front_start: anchor(front_start), body_start: anchor(body), back_start: anchor(back), reason: "按摘要、第一章、声明的标题分".into(), duplex, duplex_note, toc_at, ..LayoutDraft::default() },
        skip_tables,
        observations: a.observations,
        problems: Vec::new(),
        unsure,
    })
}
