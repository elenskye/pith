//! 排版最后一步：全部是确定性的。
//! 按规范和计划改一份副本 → 独立校验器核对保真与规范 → 只检查的项目由代码统计 → 写新文件与报告。
//! 原文件从不改写；不覆盖已有文件；保真校验没通过就不写出文件。

use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use engine_word::package::Package;
use engine_word::{checks, format, outline, report, verify};
use serde::{Deserialize, Serialize};

use super::extract::{self, Certainty, Handling, Requirement};
use super::planner::Draft;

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
    pub applied_at: String,
    /// 保真校验通过并写出了文件
    pub delivered: bool,
    pub output_path: Option<String>,
    pub report_path: Option<String>,
    pub report_md: String,
    pub fidelity_problems: usize,
    pub spec_checks: usize,
    pub spec_failed: usize,
    pub checks: Vec<CheckLine>,
    /// 白话短摘要（给工具交回）
    pub summary: String,
}

/// 排他创建新文件：绝不覆盖论文旁已有文件
fn create_unique_output(thesis: &Path, dir: &Path, out_bytes: &[u8]) -> Result<(PathBuf, PathBuf), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("建不了 {}：{e}", dir.display()))?;
    let stem = thesis.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "文档".into());
    let mut n = 1usize;
    loop {
        let name = if n == 1 { format!("{stem}（Pith 排版）") } else { format!("{stem}（Pith 排版 {n}）") };
        let docx = dir.join(format!("{name}.docx"));
        let report_path = dir.join(format!("{name} 报告.md"));
        if report_path.exists() {
            n += 1;
            continue;
        }
        match OpenOptions::new().write(true).create_new(true).open(&docx) {
            Ok(mut file) => {
                if let Err(e) = file.write_all(out_bytes) {
                    let _ = std::fs::remove_file(&docx);
                    return Err(format!("写不出 {}：{e}", docx.display()));
                }
                return Ok((docx, report_path));
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                n += 1;
            }
            Err(e) => return Err(format!("写不出 {}：{e}", docx.display())),
        }
    }
}

fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

/// 报告里「要求清单」的部分：哪些自动应用了、哪些没做、检查结果
fn requirements_md(reqs: &[Requirement], check_lines: &[CheckLine], draft: &Draft, assembled_problems: &[String]) -> String {
    let mut s = String::new();
    let auto: Vec<&Requirement> = reqs.iter().filter(|r| r.handling == Handling::Auto && r.enabled).collect();
    let off: Vec<&Requirement> = reqs.iter().filter(|r| r.handling == Handling::Auto && !r.enabled).collect();
    let structure: Vec<&Requirement> = reqs.iter().filter(|r| r.handling == Handling::Structure).collect();
    let keep: Vec<&Requirement> = reqs.iter().filter(|r| r.handling == Handling::Keep).collect();
    s.push_str("\n## 要求清单的处理\n\n");
    s.push_str(&format!("- 自动应用：{} 条（{}）\n", auto.len(), auto.iter().map(|r| r.id.as_str()).collect::<Vec<_>>().join("、")));
    let guessed: Vec<String> = auto.iter().filter(|r| r.certainty != Certainty::Explicit).map(|r| format!("{}（{}）", r.id, r.certainty.label())).collect();
    if !guessed.is_empty() {
        s.push_str(&format!("- 其中不是规范明文的：{}\n", guessed.join("、")));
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
fn run_checks(reqs: &[Requirement], o: &outline::Outline) -> Vec<CheckLine> {
    reqs.iter()
        .filter(|r| r.handling == Handling::Check)
        .map(|r| match &r.check {
            Some(c) => {
                let out = checks::run(o, c.kind, c.min, c.max);
                CheckLine { requirement: r.id.clone(), text: r.text.clone(), ok: out.ok, value: out.value, detail: out.detail }
            }
            None => CheckLine { requirement: r.id.clone(), text: r.text.clone(), ok: None, value: "—".into(), detail: "程序不会检查这一项".into() },
        })
        .collect()
}

/// 拼几行白话摘要给模型和站主看
fn plain_summary(
    delivered: bool,
    fidelity_problems: usize,
    spec_checks: usize,
    spec_failed: usize,
    check_lines: &[CheckLine],
    reqs: &[Requirement],
    report_md: &str,
) -> String {
    let mut lines = Vec::new();
    if delivered {
        let passed = spec_checks.saturating_sub(spec_failed);
        if spec_failed == 0 {
            lines.push(format!("保真校验通过（0 处问题），规范核对 {passed}/{spec_checks} 项全部符合。"));
        } else {
            lines.push(format!("保真校验通过（0 处问题），规范核对 {passed}/{spec_checks} 项符合，{spec_failed} 项不符。"));
        }
    } else {
        lines.push(format!("保真校验未通过（{fidelity_problems} 处问题），未写出文件，原稿未改动。"));
    }
    // 挑报告里的结构要点
    for l in report_md.lines().filter(|l| l.starts_with("- 分区") || l.starts_with("- 新加的分节符") || l.starts_with("- 排成三线表") || l.contains("个表格没有动")) {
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
    let structure_count = reqs.iter().filter(|r| r.handling == Handling::Structure).count();
    if structure_count > 0 {
        lines.push(format!("另有 {structure_count} 条结构/内容要求需手动处理，详见报告。"));
    }
    lines.join("\n")
}

/// `out_dir`：新文件写到哪（一般是论文旁边；论文是 Studio 存的副本时调用方另给，见 `tools::out_dir`）
pub fn apply(spec_name: &str, reqs: &[Requirement], draft: &Draft, thesis: &Path, out_dir: &Path, now: &str) -> Result<ApplyResult, String> {
    let name = thesis.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let bytes = std::fs::read(thesis).map_err(|e| format!("读不了 {name}：{e}"))?;
    let original = Package::read(&bytes).map_err(|e| format!("{name} 不是有效的 .docx：{e}"))?;
    let assembled = extract::assemble(spec_name, reqs);
    assembled.spec.validate().map_err(|e| e.to_string())?;
    if assembled.lines.iter().all(|l| l.requirement.is_none()) {
        return Err("要求清单里没有一条能自动应用的设置（都关掉了，或值读不懂），没有可排的。".into());
    }
    let plan = draft.to_plan(&format!("{name} 的文档计划"))?;

    let mut pkg = original.clone();
    let rep = format::apply_with_plan(&mut pkg, &assembled.spec, &plan).map_err(|e| format!("排版失败：{e}"))?;
    let out_bytes = pkg.write().map_err(|e| format!("排版失败：{e}"))?;
    // 从写出的字节重新读，用另一套解析器核对
    let after = Package::read(&out_bytes).map_err(|e| format!("排版结果读不回来：{e}"))?;
    let (problems, spec_checks) = verify::verify_all(&original, &after, &assembled.spec, &plan).map_err(|e| e.to_string())?;
    let check_lines = run_checks(reqs, &outline::read(&after).map_err(|e| e.to_string())?);

    let mut md = report::markdown(Some(&rep), &problems, &spec_checks);
    md.push_str(&requirements_md(reqs, &check_lines, draft, &assembled.problems));

    let delivered = problems.is_empty();
    let spec_failed = spec_checks.iter().filter(|c| !c.ok).count();
    let summary = plain_summary(delivered, problems.len(), spec_checks.len(), spec_failed, &check_lines, reqs, &md);
    let (mut output, mut report_file) = (None, None);
    if delivered {
        let (out, rp) = create_unique_output(thesis, out_dir, &out_bytes)?;
        let out_name = out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Ok(mut f) = OpenOptions::new().write(true).create_new(true).open(&rp)
            && f.write_all(format!("{md}\n---\n\n原文件：{name}（没有改动）\n排版后：{out_name}\n").as_bytes()).is_ok()
        {
            report_file = Some(rp.display().to_string());
        }
        output = Some(out.display().to_string());
    } else {
        md = format!("> 保真校验没有通过，所以没有写出文件。原文件没有改动。\n\n{md}");
    }
    Ok(ApplyResult {
        applied_at: now.to_string(),
        delivered,
        output_path: output,
        report_path: report_file,
        report_md: md,
        fidelity_problems: problems.len(),
        spec_checks: spec_checks.len(),
        spec_failed,
        checks: check_lines,
        summary,
    })
}
