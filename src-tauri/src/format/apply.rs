//! 排版最后一步：全部是确定性的。
//! 按规范和计划改一份副本 → 独立校验器核对保真与规范 → 只检查的项目由代码统计 → 写新文件与报告。
//! 原文件从不改写；不覆盖已有文件；保真校验没通过就不写出文件。

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CString;
use std::fs::{File, OpenOptions};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use engine_word::package::{Package, story_parts};
use engine_word::{NS_W, checks, format, outline, report, verify, xml};
use serde::{Deserialize, Serialize};

use super::extract::{self, Certainty, Handling, Requirement, Setting};
use super::planner::Draft;
use super::protected;
use super::paragraphs::{DirectFormatting, engine_owned};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CheckLine {
    pub requirement: String,
    pub text: String,
    /// Some(true) 符合、Some(false) 不符合、None 没找到 / 需人工核对
    pub ok: Option<bool>,
    pub value: String,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ApplyResult {
    /// 保真校验通过并写出了文件
    pub delivered: bool,
    pub output_path: Option<String>,
    pub report_path: Option<String>,
    pub report_md: String,
    pub fidelity_problems: usize,
    pub spec_checks: usize,
    pub spec_failed: usize,
    pub spec_unchecked: usize,
    pub checks: Vec<CheckLine>,
    /// 正文里照规范排的段落数
    pub styled: usize,
    /// 白话短摘要（给工具交回）
    pub summary: String,
}

/// 逐层打开目录。创建文件时只用目录描述符，目录名被换成软链接也不会跟过去。
pub(super) fn output_directory(root: &Path, relative: &Path, create: bool) -> Result<File, String> {
    let flags = libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    let mut dir = OpenOptions::new().read(true).custom_flags(flags).open(root)
        .map_err(|e| format!("打不开输出根目录 {}：{e}", root.display()))?;
    for part in relative.components() {
        let std::path::Component::Normal(name) = part else { return Err("输出目录路径不合规。".into()) };
        let name = CString::new(name.as_bytes()).map_err(|_| "输出目录名不合规。")?;
        let open = || unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), libc::O_RDONLY | flags) };
        let mut fd = open();
        if fd < 0 && create && std::io::Error::last_os_error().kind() == ErrorKind::NotFound {
            // mkdirat 和 openat 都相对已打开的父目录；并发创建时重开核对。
            unsafe { libc::mkdirat(dir.as_raw_fd(), name.as_ptr(), 0o777) };
            fd = open();
        }
        if fd < 0 {
            return Err(format!("打不开输出目录 {}：{}。请用实际文件夹。", relative.display(), std::io::Error::last_os_error()));
        }
        dir = unsafe { File::from_raw_fd(fd) };
    }
    Ok(dir)
}

/// 文件名最多这么多字节（macOS）
const NAME_BYTES: usize = 255;

/// 开头最多 `max` 字节，断在字的边界
fn cut_bytes(s: &str, max: usize) -> &str {
    let end = (0..=max.min(s.len())).rev().find(|&i| s.is_char_boundary(i)).unwrap_or(0);
    s[..end].trim_end()
}

fn create_unique_output(thesis: &Path, dir: &File, out_bytes: &[u8], md: &str) -> Result<(PathBuf, PathBuf), String> {
    let base = thesis.file_stem().map(|s| s.to_string_lossy()).unwrap_or("文档".into());
    let original = thesis.file_name().unwrap_or_default().to_string_lossy();
    let fd = dir.as_raw_fd();
    let create = |name: &CString| {
        let file = unsafe { libc::openat(fd, name.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC, 0o666) };
        if file < 0 { Err(std::io::Error::last_os_error()) } else { Ok(unsafe { File::from_raw_fd(file) }) }
    };
    for n in 1.. {
        let tail = if n == 1 { "（Pith 排版）".to_string() } else { format!("（Pith 排版 {n}）") };
        let stem = format!("{}{tail}", cut_bytes(&base, NAME_BYTES - tail.len() - " 报告.md".len()));
        let doc = format!("{stem}.docx");
        let report = format!("{stem} 报告.md");
        let doc_name = CString::new(doc.as_bytes()).map_err(|_| "输出文件名不合规。")?;
        let report_name = CString::new(report.as_bytes()).map_err(|_| "报告文件名不合规。")?;
        let mut file = match create(&doc_name) {
            Ok(f) => f,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("写不出 {doc}：{e}")),
        };
        let mut note = match create(&report_name) {
            Ok(f) => f,
            Err(e) => {
                unsafe { libc::unlinkat(fd, doc_name.as_ptr(), 0) };
                if e.kind() == ErrorKind::AlreadyExists {
                    continue;
                }
                return Err(format!("写不出 {report}：{e}"));
            }
        };
        if let Err(e) = file.write_all(out_bytes).and_then(|()| {
            writeln!(note, "{md}\n---\n\n原文件：{original}（没有改动）\n排版后：{doc}")
        }) {
            unsafe {
                libc::unlinkat(fd, doc_name.as_ptr(), 0);
                libc::unlinkat(fd, report_name.as_ptr(), 0);
            }
            return Err(format!("写不出排版文件或报告：{e}"));
        }
        return Ok((doc.into(), report.into()));
    }
    unreachable!()
}

fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

/// 报告里「要求清单」的部分：哪些自动应用了、哪些没做、检查结果
fn requirements_md(reqs: &[Requirement], extra: &[Setting], check_lines: &[CheckLine], draft: &Draft, assembled_problems: &[String]) -> String {
    let mut s = String::new();
    let auto: Vec<&Requirement> = reqs.iter().filter(|r| r.handling == Handling::Auto && r.enabled).collect();
    let off: Vec<&Requirement> = reqs.iter().filter(|r| !r.enabled).collect();
    let structure: Vec<&Requirement> = reqs.iter().filter(|r| r.enabled && r.handling == Handling::Structure).collect();
    let keep: Vec<&Requirement> = reqs.iter().filter(|r| r.handling == Handling::Keep).collect();
    s.push_str("\n## 要求清单的处理\n\n");
    s.push_str(&format!("- 自动应用：{} 条（{}）\n", auto.len(), auto.iter().map(|r| r.id.as_str()).collect::<Vec<_>>().join("、")));
    let guessed: Vec<String> = auto.iter().filter(|r| r.certainty != Certainty::Explicit).map(|r| format!("{}（{}）", r.id, r.certainty.label())).collect();
    if !guessed.is_empty() {
        s.push_str(&format!("- 其中不是规范明文的：{}\n", guessed.join("、")));
    }
    if !extra.is_empty() {
        s.push_str(&format!("- 只对这一次有效、盖过规范的：{}\n", extract::settings_summary(extra)));
    }
    if !off.is_empty() {
        s.push_str(&format!("- 未启用的：{}\n", off.iter().map(|r| r.id.as_str()).collect::<Vec<_>>().join("、")));
    }
    for p in assembled_problems {
        s.push_str(&format!("- ⚠ {p}\n"));
    }
    if !check_lines.is_empty() {
        s.push_str("\n### 只检查、不改的要求\n\n统计由程序完成，不是模型数的。「需人工核对」的程序没有检查。\n\n| 要求 | 结果 | 统计 | 说明 |\n| --- | --- | --- | --- |\n");
        for c in check_lines {
            let mark = match c.ok {
                Some(true) => "✓",
                Some(false) => "✗",
                None => "需人工核对",
            };
            s.push_str(&format!("| {} {} | {mark} | {} | {} |\n", c.requirement, cell(&c.text), cell(&c.value), cell(&c.detail)));
        }
    }
    if !structure.is_empty() {
        s.push_str("\n### 要改内容或结构、这一版没有做的要求\n\n");
        for r in &structure {
            s.push_str(&format!("- {} {}\n", r.id, r.text));
        }
    }
    if !keep.is_empty() {
        s.push_str("\n### 不动的\n\n");
        for r in &keep {
            s.push_str(&format!("- {} {}\n", r.id, r.text));
        }
    }
    if !draft.unsure.is_empty() {
        s.push_str("\n## 没把握的\n\n程序看着像标题、图题一类，但拿不准，没有动。要排的话改好样式再排一次，或在对话里说明。\n\n");
        for u in &draft.unsure {
            s.push_str(&format!("- ¶{}「{}」：{}\n", u.paragraph, u.text, u.reason));
        }
    }
    if !draft.observations.is_empty() {
        s.push_str("\n## 文档里的其他情况\n\n分析论文时看到的、计划解决不了的情况，供参考（没有经过程序核对）。\n\n");
        for o in &draft.observations {
            let at = if o.paragraphs.is_empty() { String::new() } else { format!("（第 {} 段）", o.paragraphs.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("、")) };
            s.push_str(&format!("- {}{at}\n", o.text));
        }
    }
    s
}

/// 「只检查」的要求：能对上程序检查项的由代码统计，对不上的标「需人工核对」
fn run_checks(reqs: &[Requirement], after: &Package, o: &outline::Outline) -> Result<Vec<CheckLine>, String> {
    reqs.iter()
        .filter(|r| r.handling == Handling::Check && r.enabled)
        .map(|r| match &r.check {
            Some(c) => {
                // 全文字数照 Word 的算法逐字数，要看整个包；别的项和 `checks::run` 一样
                let out = checks::run_in(after, o, c.kind, c.min, c.max).map_err(|e| e.to_string())?;
                let counted = matches!(c.kind, checks::Kind::AbstractZhChars | checks::Kind::KeywordsCount | checks::Kind::ReferencesCount | checks::Kind::WordCount);
                let (ok, detail) = if counted && c.min.is_none() && c.max.is_none() && out.ok.is_some() {
                    (None, format!("{}。未指定数值范围，统计仅供核对。", out.detail))
                } else {
                    (out.ok, out.detail)
                };
                Ok(CheckLine { requirement: r.id.clone(), text: r.text.clone(), ok, value: out.value, detail })
            }
            None => Ok(CheckLine { requirement: r.id.clone(), text: r.text.clone(), ok: None, value: "—".into(), detail: "程序不会检查这一项".into() }),
        })
        .collect()
}

/// 拼几行白话摘要给模型和站主看
fn plain_summary(
    delivered: bool,
    fidelity_problems: usize,
    totals: (usize, usize, usize),
    check_lines: &[CheckLine],
    reqs: &[Requirement],
    report_md: &str,
) -> String {
    let mut lines = Vec::new();
    if delivered {
        let (total, failed, unchecked) = totals;
        let passed = total - failed - unchecked;
        let manual = if unchecked == 0 { String::new() } else { format!("，{unchecked} 项未核对") };
        lines.push(format!("保真校验通过（0 处问题），规范核对 {passed}/{total} 项符合，{failed} 项不符{manual}。"));
    } else {
        lines.push(format!("保真校验未通过（{fidelity_problems} 处问题），未写出文件，原稿未改动。"));
    }
    // 挑报告里的结构要点
    const POINTS: &[&str] = &["- 分区", "- 新加的分节符", "- 排成三线表", "- 四线表", "- 表注", "- 编号公式", "- 脚注分隔线", "- 目录："];
    for l in report_md.lines().filter(|l| POINTS.iter().any(|p| l.starts_with(p)) || l.contains("个表格没有动")) {
        lines.push(l.trim_start_matches("- ").to_string());
    }
    if !check_lines.is_empty() {
        let mut items = Vec::new();
        for c in check_lines {
            let mark = match c.ok {
                Some(true) => "✓",
                Some(false) => "✗",
                None => "需人工核对",
            };
            items.push(format!("{} {mark}（{}）", c.requirement, c.value));
        }
        lines.push(format!("只检查项：{}", items.join("；")));
    }
    let structure_count = reqs.iter().filter(|r| r.enabled && r.handling == Handling::Structure).count();
    if structure_count > 0 {
        lines.push(format!("另有 {structure_count} 条结构/内容要求需手动处理，详见报告。"));
    }
    lines.join("\n")
}

/// 排一份要的东西
pub struct Job<'a> {
    pub spec_name: &'a str,
    pub reqs: &'a [Requirement],
    /// 只对这一次有效的设置，盖过规范
    pub extra: &'a [Setting],
    pub draft: &'a Draft,
    pub thesis: &'a Path,
    /// 新文件写到哪（一般是论文旁边；论文是 Studio 存的副本时调用方另给，见 `tools::out_dir`）
    pub out_dir: &'a Path,
    pub bytes: &'a [u8],
    pub word: Option<&'a dyn engine_word::update::Word>,
}

pub fn apply(job: &Job<'_>, open_output: impl FnOnce() -> Result<File, String>) -> Result<ApplyResult, String> {
    let &Job { spec_name, reqs, extra, draft, thesis, out_dir, bytes, word } = job;
    let name = thesis.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut original = engine_word::Document::open(bytes).map_err(|e| format!("{name} 不是有效的 .docx：{e}"))?.into_package();
    let mut assembled = extract::assemble_with(spec_name, reqs, extra);
    assembled.spec.validate().map_err(|e| e.to_string())?;
    if assembled.lines.iter().all(|l| l.requirement.is_none()) {
        return Err("要求清单里没有一条能自动应用的设置（都关掉了，或值读不懂），没有可排的。".into());
    }
    let roles = draft.to_plan(&name)?;
    let mut plan = draft.execution_plan(&name, &assembled)?;
    if plan.layout.total_labels.is_empty() {
        plan.layout.total_labels = assembled.total_labels.clone();
    }

    // open 只会为 Strict 改写命名空间。借 Word 另存前禁用外链和域更新，交回后核对各部分文字。
    let mut original_outline = outline::read(&original).map_err(|e| e.to_string())?;
    let strict = !original.changed_parts().is_empty();
    if strict {
        const SAVE_AS: &str = "无法转换这份 Strict Open XML 文件，请在 Word 里另存为普通 .docx 再排版。";
        let word = word.ok_or(SAVE_AS)?;
        let (ext, copy) = engine_word::pages::prepared(bytes).map_err(|_| SAVE_AS)?;
        if ext != "docx" { return Err(SAVE_AS.into()) }
        // prepared 会改写远程模板、外链图片。不能把这样的临时路径留在成品里。
        let input = Package::read(bytes).map_err(|_| SAVE_AS)?;
        let prepared = Package::read(&copy).map_err(|_| SAVE_AS)?;
        if input.names().iter().any(|n| n.ends_with(".rels") && input.get(n) != prepared.get(n)) {
            return Err(SAVE_AS.into());
        }
        let job = engine_word::update::Job { base: true, save: false, toc: false, fields: false };
        let base = word.update(&copy, ext, &job, &engine_word::Cancel::new()).map_err(|_| SAVE_AS)?.base.ok_or(SAVE_AS)?;
        let converted = engine_word::Document::open(&base).map_err(|_| SAVE_AS)?.into_package();
        if !converted.changed_parts().is_empty() || converted.get("word/styles.xml").is_none() {
            return Err(SAVE_AS.into());
        }
        let converted_outline = outline::read(&converted).map_err(|_| SAVE_AS)?;
        // 计划引用原稿段号和节号，不能只比较拼起来的文字。
        if original_outline.paragraphs.iter().map(|p| (&p.text, p.section))
            .ne(converted_outline.paragraphs.iter().map(|p| (&p.text, p.section))) {
            return Err(SAVE_AS.into());
        }
        let stories = story_parts(&original);
        if stories != story_parts(&converted) { return Err(SAVE_AS.into()) }
        for part in stories {
            let a = verify::story_of(&original.get_str(&part).map_err(|_| SAVE_AS)?).map_err(|_| SAVE_AS)?;
            let b = verify::story_of(&converted.get_str(&part).map_err(|_| SAVE_AS)?).map_err(|_| SAVE_AS)?;
            if a.text != b.text || a.deleted != b.deleted || a.math != b.math || a.field_codes != b.field_codes {
                return Err(SAVE_AS.into());
            }
        }
        original = converted;
        original_outline = converted_outline;
    }
    let mut pkg = original.clone();
    let paper = assembled.lines.iter().find(|l| l.target == "page" && l.prop == "paper").and_then(|l| match l.value.as_str() {
        "Letter" => Some(("Letter", (12240, 15840))),
        "Legal" => Some(("Legal", (12240, 20160))),
        _ => None,
    });
    // 固定版本的引擎只认 A4。先改纸张，后续分节和三线表直接使用正确尺寸。
    if let Some((_, (width, height))) = paper {
        const PART: &str = "word/document.xml";
        let mut doc = xml::parse(&pkg.get_str(PART).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let w = doc.prefix_of(NS_W).ok_or("正文缺少 Word 命名空间。")?;
        let body = doc.root.child_mut(&format!("{w}:body")).ok_or("缺少正文。")?;
        body.ensure_child(&format!("{w}:sectPr"), &w, &[]);
        let sect = format!("{w}:sectPr");
        let ppr = format!("{w}:pPr");
        let sections = body.els_mut().filter_map(|el| {
            if el.name == sect { Some(el) } else { el.child_mut(&ppr)?.child_mut(&sect) }
        });
        for (i, el) in sections.enumerate() {
            if plan.is_protected(i + 1) {
                continue;
            }
            let pg = el.ensure_child(&format!("{w}:pgSz"), &w, &[
                "headerReference", "footerReference", "footnotePr", "endnotePr", "type", "pgSz", "pgMar",
                "paperSrc", "pgBorders", "lnNumType", "pgNumType", "cols", "formProt", "vAlign",
                "noEndnote", "titlePg", "textDirection", "bidi", "rtlGutter", "docGrid", "printerSettings", "sectPrChange",
            ]);
            let landscape = pg.attr(&format!("{w}:orient")) == Some("landscape")
                || matches!((pg.attr(&format!("{w}:w")).and_then(|x| x.parse::<i64>().ok()), pg.attr(&format!("{w}:h")).and_then(|x| x.parse::<i64>().ok())),
                    (Some(a), Some(b)) if a > b);
            let (width, height) = if landscape { (height, width) } else { (width, height) };
            pg.set_attr(&format!("{w}:w"), &width.to_string());
            pg.set_attr(&format!("{w}:h"), &height.to_string());
        }
        pkg.set(PART, doc.to_xml().into_bytes());
    }
    // 引擎的总开关会连未指定的段落属性一起删掉。
    assembled.spec.direct_formatting.strip_paragraph_spacing = false;
    assembled.spec.direct_formatting.strip_fonts = false;
    assembled.spec.direct_formatting.strip_sizes = false;
    assembled.spec.direct_formatting.strip_colors = false;
    let mut rep = format::apply_with_plan(&mut pkg, &assembled.spec, &plan).map_err(|e| format!("排版失败：{e}"))?;
    if strict {
        rep.notes.push("Strict 原稿已借本机 Word 另存为普通 .docx，排版保真以另存的副本为准。".into());
    }
    // 原稿大纲只标角色，目录增删、冻结和规范开关都不应挪动统计边界。
    let mut recognized = original_outline.clone();
    for p in &mut recognized.paragraphs {
        if let Some(role) = roles.rule_for(&p.text).or_else(|| roles.style_map.get(&p.style.to_lowercase()).cloned()) {
            p.style = role;
        }
        if super::auto::chapter_boundary(p) {
            p.outline_level = Some(1);
        }
    }
    let mut preserve = super::auto::statement_pages(&recognized, |p| p.outline_level.is_some() || super::auto::heading_level(&p.style).is_some());
    preserve.extend(draft.unsure.iter().map(|u| u.paragraph));
    let owned = if assembled.spec.structure.equation_numbers == Some(true) { engine_owned(&original, &original_outline, &plan)? } else { BTreeSet::new() };
    // 识别为标题、题注或文献的段即使仍用 Normal，也不能按正文清理。
    for p in &original_outline.paragraphs {
        let role = recognized.paragraphs[p.index - 1].style.to_lowercase();
        let heading = super::auto::heading_level(&role).is_some();
        let special = heading || matches!(role.as_str(), "caption" | "bibliography");
        let configured = assembled.lines.iter().any(|l| l.requirement.is_some()
            && l.target == extract::target_key(&role) && l.prop != "tight_after_parent");
        if ((special && !configured) || (!heading && super::auto::chapter_boundary(p)))
            && plan.rule_for(&p.text).is_none() && !plan.style_map.contains_key(&p.style.to_lowercase())
        {
            preserve.insert(p.index);
        }
        // 规范没提表格文字、图片的，不跟着正文走：首行缩进会挤乱表格，固定行距会裁掉图片
        let alone = (p.in_table && !owned.contains(&(p.index - 1)) && assembled.spec.table_text.is_none()) || (p.figure && p.chars() == 0 && assembled.spec.figure.is_none());
        if alone && !matches!(plan.rule_for(&p.text).as_deref(), Some(r) if extract::target_key(r) != "body") {
            preserve.insert(p.index);
        }
    }
    let direct = DirectFormatting::apply(&original, &mut pkg, &original_outline, &plan, &assembled, &preserve, &rep.para_map)?;
    // 目录和分区都会挪动节号。写回和核对共用成品节号到原节号的对应。
    let mut sections = BTreeMap::new();
    if !plan.protect_sections.is_empty() {
        let out = outline::read(&pkg).map_err(|e| e.to_string())?;
        for p in &out.paragraphs {
            if let Some(i) = rep.para_map.new_to_old(p.index) {
                let section = original_outline.paragraphs[i - 1].section;
                if plan.is_protected(section) {
                    sections.insert(p.section, section);
                }
            }
        }
        if plan.is_protected(original_outline.sections.len()) {
            sections.insert(out.sections.len(), original_outline.sections.len());
        }
    }
    protected::restore(&original, &mut pkg, &direct.frozen, &rep.para_map, &sections)?;
    let names = protected::isolate(&original, &mut pkg, &direct.frozen, &mut rep, &direct.mixed)?;
    if !direct.frozen.is_empty() {
        rep.protected_paragraphs = 0;
        rep.frozen_properties = 0;
        rep.notes.retain(|l| !l.starts_with("受保护的分节 "));
        rep.styles_changed.retain(|l| l != "文档默认值");
        if let Some(body) = names.get("normal") {
            rep.styles_changed.retain(|l| l != "正文 Normal");
            rep.notes.push(format!("正文使用「{body}」，冻结段保留原来的 Normal 和文档默认值。"));
        }
        if let Some(n) = rep.untouched.remove("文本框（已按正文排版）") {
            rep.untouched.insert("文本框".into(), n);
        }
    }
    rep.figure_paragraphs = rep.figure_paragraphs.saturating_sub(direct.figure_styles_reverted);
    rep.paragraphs_cleaned = direct.paragraphs_cleaned;
    rep.runs_cleaned = direct.runs_cleaned;
    rep.parts_changed = pkg.changed_parts().into_iter().map(String::from).collect();
    let out_bytes = pkg.write().map_err(|e| format!("排版失败：{e}"))?;
    // 从写出的字节重新读，用另一套解析器核对
    let after = Package::read(&out_bytes).map_err(|e| format!("排版结果读不回来：{e}"))?;
    let (mut problems, mut spec_checks) = verify::verify_all(&original, &after, &assembled.spec, &plan).map_err(|e| e.to_string())?;
    let after_outline = outline::read(&after).map_err(|e| e.to_string())?;
    if !names.is_empty() {
        for p in &after_outline.paragraphs {
            if names.contains_key(&p.style.to_lowercase())
                && let Some(i) = rep.para_map.new_to_old(p.index)
                && !direct.frozen.contains(&i) && direct.mixed.binary_search(&i).is_err()
            {
                problems.push(verify::Problem { part: "word/document.xml".into(), kind: "样式未生效".into(), detail: format!("¶{i} 仍用原样式「{}」", p.style) });
            }
        }
        let view = protected::role_names(&after, &names)?;
        let check = verify::check_spec_with_plan(&view, &assembled.spec, &plan).map_err(|e| e.to_string())?;
        for (c, actual) in spec_checks.iter_mut().zip(check) {
            if c.item == actual.item && !c.item.starts_with("第 ") && !c.item.contains("图片") {
                *c = actual;
            }
        }
    }
    let (frozen_problems, pending) = protected::verify(&original, &after, &direct.frozen, &rep.para_map, &sections)?;
    problems.extend(frozen_problems);
    problems.extend(verify::check_para_map(&original, &after, &rep.para_map).map_err(|e| e.to_string())?);
    let (direct_problems, direct_check, unaligned) = direct.verify(&original, &after)?;
    problems.extend(direct_problems);
    spec_checks.retain(|c| c.item != "正文：冲突的直接字体 / 字号已清除");
    let manual = (unaligned > 0).then(|| direct_check.detail.clone());
    if manual.is_none() || !direct_check.ok {
        spec_checks.push(direct_check);
    }
    spec_checks.retain(|c| !sections.keys().any(|i| {
        c.item == format!("第 {i} 节：纸张") || c.item == format!("第 {i} 节：页边距")
    }));
    // 整段保留的（声明、没把握的）还是原来的样式，不算没映射
    if after_outline.paragraphs.iter().filter(|p| !p.is_empty() && plan.style_map.contains_key(&p.style.to_lowercase())).all(|p| {
        rep.para_map.new_to_old(p.index).is_none_or(|i| {
            let old = &original_outline.paragraphs[i - 1];
            direct.frozen.contains(&i) || plan.is_protected(old.section) || plan.rule_for(&old.text).is_some()
        })
    }) {
        for c in spec_checks.iter_mut().filter(|c| !c.ok && c.item == "排版计划：需映射的样式已不再使用") {
            (c.ok, c.detail) = (true, "只剩整段保留的段落".into());
        }
    }
    // 目录项复用了标题文字，文字规则只约束原稿中的段落。
    if after_outline.paragraphs.iter().all(|p| {
        rep.para_map.new_to_old(p.index).is_none_or(|i| {
            let old = &original_outline.paragraphs[i - 1];
            direct.frozen.contains(&i) || plan.rule_for(&old.text).is_none_or(|style| {
                names.get(&style).unwrap_or(&style).eq_ignore_ascii_case(&p.style)
            })
        })
    }) {
        for c in spec_checks.iter_mut().filter(|c| !c.ok && c.item == "排版计划：按文字识别的段落已套用目标样式") {
            (c.ok, c.detail) = (true, "需排的原稿段落均已套用目标样式".into());
        }
    }
    if let Some((label, dims)) = paper {
        for sec in after_outline.sections.iter().filter(|s| !sections.contains_key(&s.index)) {
            let got = (sec.width_twips, sec.height_twips);
            spec_checks.push(verify::Check {
                item: format!("第 {} 节：{label} 纸张", sec.index),
                ok: got == dims || (got.1, got.0) == dims,
                detail: format!("{}×{} twips", got.0, got.1),
            });
        }
    }
    let check_lines = run_checks(reqs, &after, &recognized)?;

    let spec_unchecked = pending.len() + usize::from(manual.is_some()) + check_lines.iter().filter(|c| c.ok.is_none()).count()
        + reqs.iter().filter(|r| r.enabled && r.handling == Handling::Structure).count();
    for c in &check_lines {
        if let Some(ok) = c.ok {
            spec_checks.push(verify::Check { item: format!("{} {}", c.requirement, c.text), ok, detail: c.value.clone() });
        }
    }
    // 引擎的二值结论不含人工项，报告和三个入口共用一份计数。
    let delivered = problems.is_empty();
    let spec_failed = spec_checks.iter().filter(|c| !c.ok).count();
    let total = spec_checks.len() + spec_unchecked;
    let passed = spec_checks.len() - spec_failed;
    let conclusion = if !delivered || spec_failed > 0 { "未通过" } else if spec_unchecked > 0 { "待核对" } else { "通过" };
    let engine_md = report::markdown(Some(&rep), &problems, &spec_checks);
    let (_, body) = engine_md.split_once("\n## ").ok_or("引擎报告缺少明细。")?;
    let mut md = format!(
        "# 排版报告\n\n**结论：{conclusion}**\n\n- 正文保真：{} 处问题\n- 规范核对：{passed}/{total} 项符合，{spec_failed} 项不符，{spec_unchecked} 项未核对。\n\n## {body}",
        problems.len()
    );
    let marks = |ns: &[usize]| {
        let mut s = ns.iter().take(30).map(|n| format!("¶{n}")).collect::<Vec<_>>().join("、");
        if ns.len() > 30 {
            s.push_str(&format!(" 等 {} 段", ns.len()));
        }
        s
    };
    if let Some(note) = manual {
        md.push_str(&format!("\n- {note}\n"));
    }
    for i in sections.keys() {
        md.push_str(&format!("\n- 第 {i} 节受保护，保留纸张、方向、页边距和栏，页眉页码按分区核对。\n"));
    }
    if !direct.frozen.is_empty() {
        md.push_str(&format!("\n- 保留原稿段落及样式：{}。\n", marks(&direct.frozen.iter().copied().collect::<Vec<_>>())));
    }
    for what in pending {
        md.push_str(&format!("\n- 未核对：{what}，需用 Word 查看。\n"));
    }
    if !direct.kept.is_empty() {
        md.push_str(&format!("\n## 保留的直接格式\n\n- 原稿有意排的段落（居中、居右、分散对齐或大字号）整段保留：{}\n", marks(&direct.kept)));
    }
    if !direct.mixed.is_empty() {
        md.push_str(&format!("\n## 人工核对\n\n- 图文同段：{}。不按图处理，核对图片位置和行距。\n", marks(&direct.mixed)));
    }
    md.push_str(&requirements_md(reqs, extra, &check_lines, draft, &assembled.problems));

    let mut summary = plain_summary(delivered, problems.len(), (total, spec_failed, spec_unchecked), &check_lines, reqs, &md);
    for problem in problems.iter().take(10) {
        summary.push_str(&format!("\n{}：{}", problem.kind, problem.detail));
    }
    let (mut output, mut report_file) = (None, None);
    if delivered {
        let (out, rp) = create_unique_output(thesis, &open_output()?, &out_bytes, &md)?;
        report_file = Some(out_dir.join(rp).display().to_string());
        output = Some(out_dir.join(out).display().to_string());
    } else {
        md = format!("> 保真校验没有通过，所以没有写出文件。原文件没有改动。\n\n{md}");
    }
    Ok(ApplyResult {
        delivered,
        output_path: output,
        report_path: report_file,
        report_md: md,
        fidelity_problems: problems.len(),
        spec_checks: total,
        spec_unchecked,
        spec_failed,
        checks: check_lines,
        styled: direct.styled,
        summary,
    })
}
