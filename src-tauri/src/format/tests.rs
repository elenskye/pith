//! 照规范排版的测试：
//! - 摘录核对、数值换算、`assemble`、计划校验、应用到合成 docx（从旧 `agent/tests.rs` 迁来）
//! - 规范存取与名字规矩、损坏的规范、旧数据一次性搬家（重名、标记、忽略运行记录）
//! - 推断项上改库卡（勾掉不启用；全不勾明文仍存；无推断项不出卡；MCP `confirmed` 参数）
//! - `pith_format_plan` 的结构片段与指定段号全文
//! - `pith_format_apply` 论文改过退回、不覆盖已有文件
//! - MCP 三个工具完整流程与软链接/越界路径拦截
//! - 真文件测试（`#[ignore]`）：用 `local/samples/real-thesis/` 原件走 `save` 规范、`save` 计划、`apply`，输出到 `local/tmp/p3-real/`

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicUsize;

use engine_word::{checks, outline, package::Package, plan::Anchor, samples as fixture, spec::Structure};
use serde_json::{Value, json};

use crate::Studio;
use crate::db::tests::temp_dir;
use crate::format::extract::{self, DocMeta, Parsed, RawRequirement, SourceDoc, assemble, parse_setting, quote_found, size_pt, validate_requirements};
use crate::format::planner::{check_rule, parse_value, read_thesis, render, render_paragraphs};
use crate::format::store::{self, SavedSpec, SpecLoadError};
use crate::format::tools::{self, InferredConfirm, PathCtx, ToolErr};
use crate::harness::perms::CHANGE;

pub(super) fn sample_docs() -> Vec<SourceDoc> {
    let text = include_str!("../../fixtures/agent/示例规范.txt").to_string();
    vec![SourceDoc { label: "R1".into(), name: "示例规范.txt".into(), chars: text.chars().count(), sha256: "sample".into(), text }]
}

fn sample_raw_reqs() -> Vec<RawRequirement> {
    let v: Value = serde_json::from_str(include_str!("../../fixtures/agent/requirements.mock.json")).unwrap();
    serde_json::from_value(v["requirements"].clone()).unwrap()
}

pub(crate) fn sample_reqs() -> Vec<extract::Requirement> {
    validate_requirements(sample_raw_reqs(), &sample_docs()).unwrap()
}

/// 存一套示例规范（推断项也启用）
pub(crate) fn sample_spec(studio: &Studio, name: &str) {
    save_reqs(studio, name, sample_reqs().into_iter().map(|r| extract::Requirement { enabled: true, ..r }).collect());
}

pub(crate) fn save_reqs(studio: &Studio, name: &str, requirements: Vec<extract::Requirement>) {
    store::save_spec(studio, &SavedSpec { name: name.into(), saved_at: crate::text::now_iso(), docs: Vec::new(), requirements, problems: Vec::new(), legacy_id: None }, &crate::notes::NEVER).unwrap();
}

pub(crate) fn make_studio(name: &str) -> (crate::db::tests::TempDir, Studio, PathBuf) {
    let dir = temp_dir(name);
    let studio = Studio::new(dir.join("Studio"));
    studio.ensure().unwrap();
    let data = dir.join("data");
    fs::create_dir_all(&data).unwrap();
    (dir, studio, data)
}

fn write_sample_spec_doc(studio: &Studio) -> PathBuf {
    let p = studio.projects().join("示例规范.txt");
    fs::write(&p, include_str!("../../fixtures/agent/示例规范.txt")).unwrap();
    p
}

pub(super) fn write_thesis(dir: &Path, name: &str, pkg: Package) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, pkg.write().unwrap()).unwrap();
    p
}

pub(super) fn direct_ctx<'a>(studio: &'a Studio, data_dir: &'a Path, resolver: tools::PathResolver<'a>) -> PathCtx<'a> {
    PathCtx { stop: &crate::notes::NEVER, studio, data_dir, resolve: resolver, studio_only: false, check_write: &|_| Ok(()), in_project: &|_| true }
}

// ---------- 1. 摘录核对、编码与数值换算 ----------

#[test]
fn plain_text_specs_in_other_encodings_and_pdf() {
    let dir = temp_dir("format-spec-encodings");
    let text = "第一章 正文用小四号宋体，行距 1.5 倍；页边距上下 2.5 厘米。";
    let gbk = dir.join("规范-gbk.txt");
    fs::write(&gbk, encoding_rs::GBK.encode(text).0).unwrap();
    let big5 = dir.join("規範-big5.md");
    fs::write(&big5, encoding_rs::BIG5.encode("第一章 正文用小四號宋體，行距 1.5 倍；頁邊距上下 2.5 釐米。").0).unwrap();
    assert_eq!(extract::read_text(&gbk).unwrap(), text);
    assert!(extract::read_text(&big5).unwrap().contains("正文用小四號宋體"));
    let bin = dir.join("坏的.txt");
    fs::write(&bin, [0u8, 1, 2, 3, 0, 0, 0, 9, 0xFF, 0, 0]).unwrap();
    assert!(extract::read_text(&bin).unwrap_err().starts_with("读不了 坏的.txt"));
    // 坏 PDF 和不支持的扩展名都报错
    let bad_pdf = dir.join("坏规范.pdf");
    fs::write(&bad_pdf, b"%PDF-broken").unwrap();
    assert!(extract::read_text(&bad_pdf).is_err());
    let bad_ext = dir.join("规范.xlsx");
    fs::write(&bad_ext, b"x").unwrap();
    assert!(extract::read_text(&bad_ext).unwrap_err().contains("不支持"));
    // 真合成 PDF 能读出文字
    let good_pdf = dir.join("规范.pdf");
    fs::write(&good_pdf, engine_pdf::samples::Sample::TextEn.generate().unwrap()).unwrap();
    let pdf_docs = extract::load_docs(&[good_pdf]).unwrap();
    assert_eq!(pdf_docs[0].label, "R1");
    assert!(pdf_docs[0].chars >= 20);
}

#[test]
fn values_are_converted_by_table() {
    assert_eq!(size_pt("小四"), Ok(12.0));
    assert_eq!(size_pt("三号"), Ok(16.0));
    assert_eq!(size_pt("五号"), Ok(10.5));
    assert_eq!(size_pt("10.5pt"), Ok(10.5));
    assert_eq!(size_pt("小五"), Ok(9.0));
    assert!(size_pt("大号").is_err() && size_pt("200pt").is_err());
    assert_eq!(parse_setting("page", "margin_top", "30mm"), Ok(Parsed::Number(3.0)));
    assert_eq!(parse_setting("page", "gutter", "1 cm"), Ok(Parsed::Number(1.0)));
    assert_eq!(parse_setting("page", "header_distance", "16毫米"), Ok(Parsed::Number(1.6)));
    assert!(parse_setting("page", "margin_top", "30").is_err(), "长度必须带单位");
    assert_eq!(parse_setting("body", "line_spacing_exact", "20磅"), Ok(Parsed::Number(20.0)));
    assert_eq!(parse_setting("heading1", "align", "center"), Ok(Parsed::Text("center".into())));
    assert_eq!(parse_setting("heading1", "color", "#000000"), Ok(Parsed::Text("000000".into())));
    assert_eq!(parse_setting("heading1", "page_break_before", "true"), Ok(Parsed::Flag(true)));
    assert!(parse_setting("body", "margin_top", "30mm").is_err(), "页面属性不能用在正文上");
    assert!(parse_setting("page", "size", "小四").is_err());
    assert_eq!(parse_setting("page", "paper", "Letter"), Ok(Parsed::Text("Letter".into())));
    assert_eq!(parse_setting("page", "paper", "legal"), Ok(Parsed::Text("Legal".into())));
    assert_eq!(parse_setting("normal", "size", "18"), Ok(Parsed::Number(18.0)));
    assert_eq!(parse_setting("heading 1", "size", "18"), Ok(Parsed::Number(18.0)));
    assert!(parse_setting("heading1", "space_before", "0.5 行").unwrap_err().contains("写磅"));
    assert!(parse_setting("heading1", "space_after", "1 line").unwrap_err().contains("写磅"));
    assert_eq!(parse_setting("page", "margin_left", "1in"), Ok(Parsed::Number(2.54)));
    assert_eq!(parse_setting("page", "header_distance", "0.5 inch"), Ok(Parsed::Number(1.27)));
    assert_eq!(parse_setting("body", "space_before", "0.25in"), Ok(Parsed::Number(18.0)));
    assert_eq!(Parsed::Number(10.5).display("size"), "10.5 磅");
    assert_eq!(Parsed::Number(3.0).display("margin_top"), "3 cm");
}

#[test]
fn quotes_and_settings_are_strictly_verified() {
    let docs = sample_docs();
    assert!(quote_found(&docs, "R1", "页边距：上 30 mm，下 25 mm"));
    assert!(quote_found(&docs, "r1", "页边距:上30mm,下25mm"));
    assert!(!quote_found(&docs, "R1", "页边距：上 35 mm"), "改了数值的摘录找不到");
    assert!(!quote_found(&docs, "R2", "页边距：上 30 mm"), "文档代号不对");
    assert!(!quote_found(&docs, "R1", "A4"), "太短的摘录不算核对");

    let ok = sample_reqs();
    assert!(ok.len() >= 10);
    assert!(ok.iter().any(|r| r.check.as_ref().is_some_and(|c| c.kind == checks::Kind::AbstractZhChars && c.min == Some(300.0) && c.max == Some(500.0))));

    // 找不到摘录或设置值不对会列出来退回
    let bad: Vec<RawRequirement> = serde_json::from_value(json!([
        {
            "id": "A1", "group": "页面", "text": "边距",
            "sources": [{ "doc": "R1", "section": "1", "quote": "这句原文里根本没有" }],
            "certainty": "explicit", "handling": "auto", "note": "",
            "settings": [{ "target": "body", "prop": "size", "value": "很大" }],
            "check": { "kind": "none", "min": "", "max": "" }
        }
    ])).unwrap();
    let err = validate_requirements(bad, &docs).unwrap_err();
    assert!(err.contains("这句原文里根本没有") && err.contains("很大"), "{err}");
}

#[test]
fn spec_is_assembled_with_provenance_and_defaults() {
    let reqs = sample_reqs();
    let a = assemble("示例规范", &reqs);
    assert!(a.problems.is_empty(), "{:?}", a.problems);
    let s = &a.spec;
    assert_eq!(s.page.paper.as_deref(), Some("A4"));
    assert_eq!((s.page.margins_cm.top, s.page.margins_cm.bottom, s.page.gutter_cm), (Some(3.0), Some(2.5), Some(1.0)));
    assert_eq!((s.body.size_pt, s.body.line_spacing_exact_pt, s.body.first_line_indent_chars), (Some(12.0), Some(20.0), Some(2.0)));
    assert_eq!(s.body.font_east_asia.as_deref(), Some("宋体"));
    let h1 = &s.headings[0];
    assert_eq!((h1.level, h1.style.size_pt, h1.style.page_break_before), (1, Some(16.0), Some(true)));
    assert!(s.headings.iter().all(|h| h.style.bold.is_none()), "没规定的不进规范");
    assert!(s.figure.is_none());
    assert!(!a.lines.iter().any(|l| l.target == "figure"));
}

// ---------- 2. 计划校验与段号全文 ----------

#[test]
fn brief_and_paragraph_range_rendering() {
    let pkg = Package::read(&fixture::build_real_like().write().unwrap()).unwrap();
    let o = outline::read(&pkg).unwrap();
    let long = "它讨论图中的结果而不是图的题注";
    let (brief, sent_brief) = render(&o);
    assert!(!brief.contains(long), "结构和片段不该带整段正文");
    assert!(sent_brief < o.paragraphs.iter().map(|p| p.chars()).sum::<usize>());

    // 按段号范围取那几段全文
    let idx = o.paragraphs.iter().find(|p| p.text.contains(long)).unwrap().index;
    let partial = render_paragraphs(&o, &format!("{}-{}", idx.saturating_sub(1).max(1), idx)).unwrap();
    assert!(partial.contains(long), "{partial}");
    assert!(partial.contains(&format!("¶{idx}")), "{partial}");
    assert!(render_paragraphs(&o, "0-2").is_err());
    assert!(render_paragraphs(&o, "9999").is_err());
    assert!(render_paragraphs(&o, "5-2").is_err());
}

#[test]
fn plan_is_checked_against_the_document() {
    let pkg = Package::read(&fixture::build_real_like().write().unwrap()).unwrap();
    let o = outline::read(&pkg).unwrap();
    let mut reply = json!({
        "summary": "s",
        "style_map": [
            { "from": "normal (web)", "to": "normal", "reason": "粘贴来的正文" },
            { "from": "不存在的样式", "to": "normal", "reason": "" },
            { "from": "p1", "to": "normal", "reason": "" }
        ],
        "paragraph_rules": [
            { "pattern": "^(图|表)\\s*\\d+(\\s|：)", "max_chars": 40, "style": "caption", "reason": "题注" },
            { "pattern": "(?<=图)\\d", "max_chars": 0, "style": "caption", "reason": "不支持的语法" }
        ],
        "protect_sections": [{ "section": 1, "reason": "封面" }, { "section": 9, "reason": "没有这一节" }],
        "layout": { "front_start": 0, "body_start": 5, "back_start": 2, "reason": "正文从「1 引言」开始" },
        "skip_tables": [{ "table": 3, "reason": "没有这个表格" }],
        "observations": [{ "text": "图没有按章编号", "paragraphs": [8, 999] }]
    });
    let error = parse_value(&reply, &o, &Structure::default()).unwrap_err();
    assert!(error.contains("draft.paragraph_rules[2].pattern"), "{error}");
    reply["paragraph_rules"].as_array_mut().unwrap().pop();
    reply["style_map"][0]["to"] = json!("keep");
    let error = parse_value(&reply, &o, &Structure::default()).unwrap_err();
    assert!(error.contains("draft.style_map[1].to") && error.contains("keep") && error.contains("normal"), "{error}");
    reply["style_map"][0]["to"] = json!("body");
    let mut too_long = reply.clone();
    too_long["paragraph_rules"][0]["pattern"] = json!("字".repeat(301));
    let error = parse_value(&too_long, &o, &Structure::default()).unwrap_err();
    assert!(error.contains("draft.paragraph_rules[1].pattern") && error.contains("300"), "{error}");
    let error = parse_value(&reply, &o, &Structure::default()).unwrap_err();
    assert!(error.contains("999"), "{error}");
    reply["observations"][0]["paragraphs"] = json!([8]);
    let error = parse_value(&reply, &o, &Structure::default()).unwrap_err();
    for problem in ["不存在的样式", "9", "正文之后", "3"] {
        assert!(error.contains(problem), "{error}");
    }
    reply["style_map"].as_array_mut().unwrap().remove(1);
    reply["protect_sections"].as_array_mut().unwrap().pop();
    reply["layout"]["back_start"] = json!(0);
    reply["skip_tables"] = json!([]);
    let d = parse_value(&reply, &o, &Structure::default()).unwrap();
    assert_eq!(d.style_map.iter().map(|m| m.from.as_str()).collect::<Vec<_>>(), ["Normal (Web)", "p1"]);
    assert_eq!(d.paragraph_rules.len(), 1);
    assert_eq!(d.protect_sections.iter().map(|p| p.section).collect::<Vec<_>>(), [1]);
    assert_eq!(d.layout.body_start, Some(Anchor { paragraph: 5, text: "1 引言".into() }));
    assert_eq!((d.layout.front_start.clone(), d.layout.back_start.clone(), d.skip_tables.len()), (None, None, 0));
    assert!(d.problems.is_empty(), "{:?}", d.problems);
    let hits = outline::preview(&o, &d.to_plan("预览").unwrap());
    assert!(hits.iter().any(|h| h.to == "caption" && h.count == 1));
    assert!(check_rule("^图\\s*\\d", "caption").is_ok());
    assert!(check_rule("^(图", "caption").is_err());
    assert!(check_rule("^图", "title").is_err());
}

// ---------- 3. 规范存取、名字规矩与损坏检测 ----------

#[test]
fn spec_storage_name_rules_and_broken_detection() {
    let (_dir, studio, _data) = make_studio("format-store-rules");
    for bad in ["", " 开头空格", "结尾空格 ", ".hidden", "a/b", "a\\b", "含\n换行", &"长".repeat(61)] {
        assert!(store::validate_spec_name(bad).is_err(), "{bad:?}");
    }
    assert!(store::validate_spec_name("重庆大学-2023").is_ok());
    assert!(store::validate_spec_name(&"名".repeat(60)).is_ok());

    let saved = SavedSpec {
        name: "示例-2026".into(),
        saved_at: "2026-12-15T00:00:00Z".into(),
        docs: vec![DocMeta { label: "R1".into(), name: "示例规范.txt".into(), chars: 100, sha256: "a".repeat(64) }],
        requirements: sample_reqs(),
        problems: Vec::new(),
        legacy_id: None,
    };
    let path = store::save_spec(&studio, &saved, &crate::notes::NEVER).unwrap();
    assert_eq!(path, studio.skills().join("pith-format/specs/示例-2026.json"));
    let (loaded, assembled) = store::load_spec(&studio, "示例-2026").unwrap();
    assert!(store::save_spec(&studio, &saved, &crate::notes::NEVER).unwrap_err().to_string().contains("已存在"));
    assert_eq!(loaded, saved);
    let mut bad_hash = saved.clone();
    bad_hash.name = "坏哈希".into();
    bad_hash.docs[0].sha256 = "12345678901中".into();
    fs::write(path.with_file_name("坏哈希.json"), serde_json::to_vec(&bad_hash).unwrap()).unwrap();
    assert!(store::load_spec(&studio, "坏哈希").unwrap_err().to_string().contains("docs[].sha256"));
    assert!(!assembled.lines.is_empty());

    // 外面手改坏了一份规范：列表标「损坏」，加载拒绝
    let specs_dir = studio.skills().join("pith-format/specs");
    fs::write(specs_dir.join("手改坏了.json"), "{ not json").unwrap();
    let mut bad_setting = saved.clone();
    bad_setting.name = "设置坏了".into();
    bad_setting.requirements[0].settings[0].value = "瞎写的值".into();
    fs::write(specs_dir.join("设置坏了.json"), serde_json::to_vec_pretty(&bad_setting).unwrap()).unwrap();

    let list = store::list_specs(&studio).unwrap();
    let find = |n: &str| list.iter().find(|e| e.name == n).unwrap();
    assert!(!find("示例-2026").broken);
    assert!(find("手改坏了").broken && find("手改坏了").error.is_some());
    assert!(find("设置坏了").broken && find("设置坏了").error.is_some());
    assert!(matches!(store::load_spec(&studio, "手改坏了"), Err(SpecLoadError::Broken(_))));
    assert!(matches!(store::load_spec(&studio, "设置坏了"), Err(SpecLoadError::Broken(_))));
    assert!(matches!(store::load_spec(&studio, "没有这份"), Err(SpecLoadError::NotFound(_))));

    store::delete_spec(&studio, "示例-2026", &crate::notes::NEVER).unwrap();
    assert!(matches!(store::load_spec(&studio, "示例-2026"), Err(SpecLoadError::NotFound(_))));
}

// ---------- 4. 旧数据一次性搬家 ----------

#[test]
fn legacy_rulesets_migrate_once_with_dedup_and_marker() {
    let (_dir, studio, data) = make_studio("format-legacy-migrate");
    let legacy = data.join("format");
    let reqs = sample_reqs();
    let write_old = |id: &str, name: &str| {
        let d = legacy.join(id);
        fs::create_dir_all(d.join("runs")).unwrap();
        let rs = json!({
            "id": id,
            "name": name,
            "createdAt": "2026-11-10T08:00:00Z",
            "mock": false,
            "docs": [{ "label": "R1", "name": "规范.doc", "chars": 200, "sha256": "deadbeef", "text": "全文很长不搬" }],
            "requirements": reqs,
            "problems": [],
            "call": null
        });
        fs::write(d.join("ruleset.json"), serde_json::to_vec_pretty(&rs).unwrap()).unwrap();
        // 旧运行记录不搬
        fs::write(d.join("runs/01ARZ3NDEKTSV4RRFFQ69G5FAA.json"), r#"{"id":"01ARZ3NDEKTSV4RRFFQ69G5FAA"}"#).unwrap();
    };
    write_old("01ARZ3NDEKTSV4RRFFQ69G5FA1", "重庆大学-2023");
    write_old("01ARZ3NDEKTSV4RRFFQ69G5FA2", "重庆大学-2023");
    // 坏的旧规范只记日志、不挡别的
    fs::create_dir_all(legacy.join("01ARZ3NDEKTSV4RRFFQ69G5FA3")).unwrap();
    fs::write(legacy.join("01ARZ3NDEKTSV4RRFFQ69G5FA3/ruleset.json"), "{坏").unwrap();

    let count = store::migrate_legacy_rulesets(&data, &studio).unwrap();
    assert_eq!(count, 2);
    assert!(legacy.join(".migrated").is_file());
    fs::write(legacy.join(".migrated"), "").unwrap();
    assert_eq!(store::migrate_legacy_rulesets(&data, &studio).unwrap(), 0, "空标记不算完成但重试不重复搬");
    assert!(!fs::read_to_string(legacy.join(".migrated")).unwrap().is_empty());
    let list = store::list_specs(&studio).unwrap();
    let names: Vec<&str> = list.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["重庆大学-2023", "重庆大学-2023-2"]);
    assert!(list.iter().all(|e| !e.broken));
    assert!(!data.join("format/plans").exists(), "旧 runs 不搬进 plans");

    // 第二次启动不再搬（即使删掉 Studio 里那份）
    let trash = store::delete_spec(&studio, "重庆大学-2023-2", &crate::notes::NEVER).unwrap();
    assert!(trash.is_file());
    assert_eq!(trash.file_name().unwrap(), "重庆大学-2023-2.json");
    fs::remove_file(legacy.join(".migrated")).unwrap();
    fs::create_dir(legacy.join(".migrated")).unwrap();
    assert!(store::migrate_legacy_rulesets(&data, &studio).is_err(), "目录不能充当完成标记");
    assert_eq!(store::list_specs(&studio).unwrap().len(), 1, "标记提交失败也不会搬出重复件");
    fs::remove_dir(legacy.join(".migrated")).unwrap();
    assert_eq!(store::migrate_legacy_rulesets(&data, &studio).unwrap(), 0);
    assert_eq!(store::list_specs(&studio).unwrap().len(), 1);
}

// ---------- 5. 推断项改库卡与 MCP confirmed ----------

#[test]
fn inferred_items_show_change_card_and_respect_unchecked_and_mcp_confirmed() {
    let (_dir, studio, data) = make_studio("format-inferred-card");
    let doc = write_sample_spec_doc(&studio);
    let resolve = |raw: &str| -> Result<(PathBuf, Option<String>), ToolErr> { Ok((PathBuf::from(raw), None)) };
    let ctx = direct_ctx(&studio, &data, &resolve);

    // 1) 有两条推断项：卡上只出这两条；站主只勾第一条，第二条存成不启用，明文全启用
    let reqs = json!([
        {
            "id": "A1", "group": "页面", "text": "A4 纸",
            "sources": [{ "doc": "R1", "section": "1", "quote": "页边距：上 30 mm，下 25 mm" }],
            "certainty": "explicit", "handling": "auto", "note": "",
            "settings": [{ "target": "page", "prop": "paper", "value": "A4" }],
            "check": { "kind": "none", "min": "", "max": "" }
        },
        {
            "id": "B1", "group": "正文", "text": "推断正文字号小四",
            "sources": [], "certainty": "inferred", "handling": "auto", "note": "惯例",
            "settings": [{ "target": "body", "prop": "size", "value": "小四" }],
            "check": { "kind": "none", "min": "", "max": "" }
        },
        {
            "id": "B2", "group": "标题", "text": "推断一级标题加粗",
            "sources": [], "certainty": "inferred", "handling": "auto", "note": "惯例",
            "settings": [{ "target": "heading1", "prop": "bold", "value": "true" }],
            "check": { "kind": "none", "min": "", "max": "" }
        }
    ]);
    let args = json!({ "action": "save", "name": "带推断", "docs": [doc.display().to_string()], "requirements": reqs });
    let seen_cards = AtomicUsize::new(0);
    let ask = |card: &crate::harness::AskCard| -> Option<Vec<String>> {
        seen_cards.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(card.kind, CHANGE);
        assert_eq!(card.changes.len(), 2, "只放推断项，不放明文项");
        assert_eq!(card.changes[0].id, "B1");
        assert_eq!(card.changes[0].target, "推断正文字号小四");
        assert!(card.changes[0].after.as_deref().unwrap().contains("12 磅"));
        Some(vec!["B1".into()])
    };
    let out = tools::spec(&args, &ctx, InferredConfirm::Card(&ask)).unwrap();
    assert_eq!(seen_cards.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(out.text.contains("B1") && out.text.contains("B2"));
    let (saved, assembled) = store::load_spec(&studio, "带推断").unwrap();
    let enabled_of = |id: &str| saved.requirements.iter().find(|r| r.id == id).unwrap().enabled;
    assert_eq!((enabled_of("A1"), enabled_of("B1"), enabled_of("B2")), (true, true, false));
    assert_eq!(assembled.spec.body.size_pt, Some(12.0));
    assert!(assembled.spec.headings.is_empty(), "勾掉的 B2 没进规范");

    let mut cancelled = args.clone();
    cancelled["name"] = json!("取消");
    let rejected = tools::spec(&cancelled, &ctx, InferredConfirm::Card(&|_| None)).unwrap_err();
    assert!(rejected.to_string().contains("未保存"));
    assert!(matches!(store::load_spec(&studio, "取消"), Err(SpecLoadError::NotFound(_))));

    // 2) 全不勾：明文照存，推断全不启用
    let ask_none = |_card: &crate::harness::AskCard| -> Option<Vec<String>> { Some(Vec::new()) };
    let args2 = json!({ "action": "save", "name": "全不勾", "docs": [doc.display().to_string()], "requirements": reqs });
    tools::spec(&args2, &ctx, InferredConfirm::Card(&ask_none)).unwrap();
    let (saved2, _) = store::load_spec(&studio, "全不勾").unwrap();
    assert!(saved2.requirements.iter().find(|r| r.id == "A1").unwrap().enabled);
    assert!(!saved2.requirements.iter().find(|r| r.id == "B1").unwrap().enabled);
    assert!(!saved2.requirements.iter().find(|r| r.id == "B2").unwrap().enabled);

    // 3) 没有推断项：不出卡
    let only_explicit = json!([
        {
            "id": "A1", "group": "页面", "text": "A4 纸",
            "sources": [{ "doc": "R1", "section": "1", "quote": "页边距：上 30 mm，下 25 mm" }],
            "certainty": "explicit", "handling": "auto", "note": "",
            "settings": [{ "target": "page", "prop": "paper", "value": "A4" }],
            "check": { "kind": "none", "min": "", "max": "" }
        }
    ]);
    let args3 = json!({ "action": "save", "name": "无推断", "docs": [doc.display().to_string()], "requirements": only_explicit });
    let never_ask = |_: &crate::harness::AskCard| -> Option<Vec<String>> { panic!("没有推断项不该出卡") };
    tools::spec(&args3, &ctx, InferredConfirm::Card(&never_ask)).unwrap();

    // 4) MCP confirmed：未列出的推断项存成不启用，结果里列出来
    let args4 = json!({ "action": "save", "name": "MCP版", "docs": [doc.display().to_string()], "requirements": reqs });
    let out4 = tools::spec(&args4, &ctx, InferredConfirm::List(vec!["B2".into()])).unwrap();
    assert_eq!(out4.data["unconfirmedInferred"].as_array().unwrap().len(), 1);
    assert_eq!(out4.data["unconfirmedInferred"][0]["id"], "B1");
    let (saved4, _) = store::load_spec(&studio, "MCP版").unwrap();
    assert!(!saved4.requirements.iter().find(|r| r.id == "B1").unwrap().enabled);
    assert!(saved4.requirements.iter().find(|r| r.id == "B2").unwrap().enabled);
}

// ---------- 6. 完整流程：改过论文退回、不覆盖、结构与检查项 ----------

#[test]
fn apply_refuses_modified_thesis_and_never_overwrites() {
    let (_dir, studio, data) = make_studio("format-apply-flow");
    let doc = write_sample_spec_doc(&studio);
    let thesis = write_thesis(&studio.projects(), "完整论文.docx", fixture::build_thesis_like());
    let before = fs::read(&thesis).unwrap();
    let resolve = |raw: &str| -> Result<(PathBuf, Option<String>), ToolErr> { Ok((PathBuf::from(raw), None)) };
    let ctx = direct_ctx(&studio, &data, &resolve);

    // 1) save 规范（全部示例要求，允许推断项启用）
    let raw: Value = serde_json::from_str(include_str!("../../fixtures/agent/requirements.mock.json")).unwrap();
    let confirmed: Vec<String> = raw["requirements"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["certainty"] == "inferred")
        .map(|r| r["id"].as_str().unwrap().into())
        .collect();
    tools::spec(&json!({ "action": "save", "name": "示例规范", "docs": [doc.display().to_string()], "requirements": raw["requirements"] }), &ctx, InferredConfirm::List(confirmed)).unwrap();

    // 2) plan read（默认结构和片段）+ save
    let read_out = tools::plan(&json!({ "action": "read", "thesis": thesis.display().to_string(), "spec": "示例规范" }), &ctx).unwrap();
    assert!(read_out.text.contains("结构和片段") && read_out.text.contains("正文"));
    let t = read_thesis(&thesis).unwrap();
    let find_para = |pred: &dyn Fn(&str) -> bool| t.outline.paragraphs.iter().find(|p| !p.in_table && pred(&p.text.chars().filter(|c| !c.is_whitespace()).collect::<String>())).unwrap().index;
    let front = find_para(&|s| s == "摘要");
    let body = find_para(&|s| s == "1引言");
    let back = find_para(&|s| s == "原创性声明");
    let mut save = json!({
        "action": "save",
        "thesis": thesis.display().to_string(),
        "sha256": read_out.data["sha256"],
        "spec": "示例规范",
        "draft": {
            "summary": "合成论文计划",
            "style_map": [],
            "paragraph_rules": [{ "pattern": "^(图|表)\\s*[A-Z]?\\d+(\\.\\d+)*(\\s|：|:)", "max_chars": 40, "style": "caption", "reason": "题注" }],
            "protect_sections": [],
            "layout": { "front_start": front, "body_start": body, "back_start": back, "reason": "分区" },
            "skip_tables": [],
            "observations": []
        }
    });
    // 这份合成原稿没有 Normal (Web)。计划不能丢掉错误的映射后照存。
    save["draft"]["style_map"] = json!([{ "from": "Normal (Web)", "to": "normal", "reason": "正文" }]);
    let error = tools::plan(&save, &ctx).unwrap_err();
    assert!(error.to_string().contains("Normal (Web)"), "{error}");
    save["draft"]["style_map"] = json!([]);
    let plan_out = tools::plan(&save, &ctx).unwrap();
    let plan_id = plan_out.data["plan"].as_str().unwrap().to_string();

    let mut changed = before.clone();
    changed.push(0);
    fs::write(&thesis, &changed).unwrap();
    let stale = tools::plan(&json!({"action":"save","thesis":thesis,"spec":"示例规范","sha256":read_out.data["sha256"],"draft":{}}), &ctx).unwrap_err();
    assert!(stale.to_string().contains("从读取后改过"));
    fs::write(&thesis, &before).unwrap();

    // 3) 第一次 apply：写出新文件和报告，原文件不动
    let applied1 = tools::apply_plan(&json!({ "plan": plan_id }), &ctx).unwrap();
    assert_eq!(applied1.data["delivered"], true);
    assert_eq!(applied1.data["fidelityProblems"], 0);
    assert_eq!(applied1.data["specFailed"], 1, "{}\n{}", applied1.text, fs::read_to_string(applied1.data["reportPath"].as_str().unwrap()).unwrap());
    assert!(applied1.data["specUnchecked"].as_u64().unwrap() >= 2);
    assert!(applied1.text.contains("1 项不符"));
    assert_eq!(fs::read(&thesis).unwrap(), before);
    let out1 = applied1.data["outputPath"].as_str().unwrap();
    assert!(out1.ends_with("完整论文（Pith 排版）.docx") && Path::new(out1).is_file());

    // 4) 第二次 apply 不覆盖已有文件
    let applied2 = tools::apply_plan(&json!({ "plan": plan_id }), &ctx).unwrap();
    let out2 = applied2.data["outputPath"].as_str().unwrap();
    assert!(out2.ends_with("完整论文（Pith 排版 2）.docx") && Path::new(out2).is_file());

    // 5) 论文改过之后 apply 退回
    let mut modified = before.clone();
    modified.push(0);
    fs::write(&thesis, modified).unwrap();
    let err = tools::apply_plan(&json!({ "plan": plan_id }), &ctx).unwrap_err();
    assert!(err.to_string().contains("论文改过了，重新出计划"), "{err}");
    fs::write(&thesis, &before).unwrap();
    let (saved, _) = store::load_spec(&studio, "示例规范").unwrap();
    tools::spec(&json!({"action":"set","name":"示例规范","requirement":saved.requirements[0].id,"enabled":false}), &ctx, InferredConfirm::List(vec![])).unwrap();
    let error = tools::apply_plan(&json!({"plan":plan_id}), &ctx).unwrap_err();
    assert!(error.to_string().contains("规范改过了"), "{error}");

}

// ---------- MCP 三个工具完整端到端 + 路径安全 ----------

#[test]
fn mcp_three_format_tools_end_to_end_and_studio_fence() {
    let dir = temp_dir("format-mcp-e2e");
    let state = crate::AppState::init(crate::paths::DataPaths::new(dir.join("data")));
    let studio = state.studio();
    let ctx = crate::pith_tools::Ctx::outside(&state, crate::pith_tools::Client::new("Claude-AI"), crate::pith_tools::Origin::Local);

    // 放一份规范和论文进 Studio/Projects
    fs::write(studio.projects().join("规范.txt"), include_str!("../../fixtures/agent/示例规范.txt")).unwrap();
    fs::write(studio.projects().join("论文.docx"), fixture::build_real_like().write().unwrap()).unwrap();

    // 1) 拒绝对外路径和软链接
    let outside = dir.join("outside.txt");
    fs::write(&outside, include_str!("../../fixtures/agent/示例规范.txt")).unwrap();
    assert_eq!(crate::pith_tools::call("pith_format_spec", &json!({ "action": "read", "docs": [outside.display().to_string()] }), &ctx).unwrap_err().kind, "invalid_args");
    std::os::unix::fs::symlink(&outside, studio.projects().join("link.txt")).unwrap();
    assert_eq!(crate::pith_tools::call("pith_format_spec", &json!({ "action": "read", "docs": ["Projects/link.txt"] }), &ctx).unwrap_err().kind, "not_found");

    fs::copy(studio.projects().join("论文.docx"), dir.join("outside.docx")).unwrap();
    for thesis in [dir.join("outside.docx").display().to_string(), "../outside.docx".into()] {
        assert_eq!(crate::pith_tools::call("pith_format_apply", &json!({ "thesis": thesis, "spec": "学校规范" }), &ctx).unwrap_err().kind, "invalid_args", "一步排完同样只认 Studio 里的");
    }

    // 2) pith_format_spec: read → save (with unconfirmed inferred) → set → get → list
    let r = crate::pith_tools::call("pith_format_spec", &json!({ "action": "read", "docs": ["Projects/规范.txt"] }), &ctx).unwrap();
    assert!(r.text.contains("R1") && r.text.contains("页边距"));

    let raw: Value = serde_json::from_str(include_str!("../../fixtures/agent/requirements.mock.json")).unwrap();
    let mut save = json!({ "action": "save", "name": "学校规范", "docs": ["Projects/规范.txt"], "requirements": raw["requirements"] });
    for id in ["B9", "A1"] {
        save["confirmed"] = json!([id]);
        let error = crate::pith_tools::call("pith_format_spec", &save, &ctx).unwrap_err();
        assert_eq!(error.kind, "invalid_args");
        assert!(error.hint.contains(id) && error.hint.contains("confirmed"), "{error:?}");
        assert!(store::load_spec(&studio, "学校规范").is_err());
    }
    save["confirmed"] = json!([]);
    let s = crate::pith_tools::call("pith_format_spec", &save, &ctx).unwrap();
    assert_eq!(s.data["name"], "学校规范");
    let unconfirmed = s.data["unconfirmedInferred"].as_array().unwrap();
    if let Some(first_id) = unconfirmed.first().and_then(|v| v["id"].as_str()) {
        let updated = crate::pith_tools::call("pith_format_spec", &json!({ "action": "set", "name": "学校规范", "requirement": first_id, "enabled": true }), &ctx).unwrap();
        assert!(updated.text.contains("已启用"));
    }
    let g = crate::pith_tools::call("pith_format_spec", &json!({ "action": "get", "name": "学校规范" }), &ctx).unwrap();
    assert!(g.text.contains("学校规范"));
    let l = crate::pith_tools::call("pith_format_spec", &json!({ "action": "list" }), &ctx).unwrap();
    assert!(l.text.contains("学校规范"));

    // 3) pith_format_plan: read (brief) → read (paragraphs) → save
    let pr = crate::pith_tools::call("pith_format_plan", &json!({ "action": "read", "thesis": "Projects/论文.docx", "spec": "学校规范" }), &ctx).unwrap();
    assert_eq!(pr.data["mode"], "brief");
    let pp = crate::pith_tools::call("pith_format_plan", &json!({ "action": "read", "thesis": "Projects/论文.docx", "spec": "学校规范", "paragraphs": "1-3" }), &ctx).unwrap();
    assert_eq!(pp.data["mode"], "paragraphs");
    assert!(pp.text.contains("¶1"));
    let ps = crate::pith_tools::call(
        "pith_format_plan",
        &json!({
            "action": "save",
            "thesis": "Projects/论文.docx",
            "sha256": pr.data["sha256"],
            "spec": "学校规范",
            "draft": {
                "summary": "MCP 计划",
                "style_map": [{ "from": "Normal (Web)", "to": "normal", "reason": "正文" }],
                "paragraph_rules": [{ "pattern": "^(图|表)\\s*\\d+(\\s|：)", "max_chars": 40, "style": "caption", "reason": "题注" }],
                "protect_sections": [],
                "layout": { "front_start": 0, "body_start": 0, "back_start": 0, "reason": "" },
                "skip_tables": [],
                "observations": []
            }
        }),
        &ctx,
    )
    .unwrap();
    let plan_id = ps.data["plan"].as_str().unwrap().to_string();

    // 4) pith_format_apply
    let ap = crate::pith_tools::call("pith_format_apply", &json!({ "plan": plan_id }), &ctx).unwrap();
    assert_eq!(ap.data["delivered"], true);
    let rel_out = ap.data["outputPath"].as_str().unwrap();
    assert_eq!(rel_out, "Projects/论文（Pith 排版）.docx");
    assert!(studio.root.join(rel_out).is_file());

    // 5) delete
    let del = crate::pith_tools::call("pith_format_spec", &json!({ "action": "delete", "name": "学校规范" }), &ctx).unwrap();
    assert_eq!(del.data["deleted"], "学校规范");
    assert!(studio.abs(del.data["archivedPath"].as_str().unwrap()).unwrap().is_file());
}

// ---------- 9. 真文件测试（#[ignore]，手动跑；只读原件，输出写到 local/tmp/p3-real/） ----------

#[test]
#[ignore]
fn real_thesis_format_flow() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let sample_root = repo.join("local/samples/real-thesis");
    let src_dir = sample_root.join("src");
    let out_root = repo.join("local/tmp/p3-real");
    if out_root.exists() {
        fs::remove_dir_all(&out_root).unwrap();
    }
    let studio = Studio::new(out_root.join("Studio"));
    studio.ensure().unwrap();
    let data = out_root.join("data");
    fs::create_dir_all(&data).unwrap();

    // 三份原件规范（只读）
    let req_docs: Vec<String> = ["Requirement_1.doc", "Requirement_2.doc", "Requirement_3.doc"].into_iter().map(|n| src_dir.join(n).display().to_string()).collect();

    // 对照 cqu-2023.spec.json 和三份原件整理出的要求清单（全部逐字摘录自 R1 / R2）
    let cqu_spec: engine_word::spec::Spec = engine_word::spec::Spec::from_json(&fs::read_to_string(sample_root.join("cqu-2023.spec.json")).unwrap()).unwrap();
    let fmt_cm = |v: Option<f64>| format!("{}cm", v.unwrap());
    let cqu_requirements = json!([
        {
            "id": "A1", "group": "页面与通用", "text": "A4 纸打印，30 页及以上双面打印",
            "sources": [{ "doc": "R1", "section": "2.1", "quote": "须用A4（210×297mm）标准大小的白纸打印（30页及以上的用双面打印）" }],
            "certainty": "explicit", "handling": "auto", "note": "",
            "settings": [
                { "target": "page", "prop": "paper", "value": cqu_spec.page.paper.clone().unwrap() },
                { "target": "layout", "prop": "duplex_from_pages", "value": "30" }
            ],
            "check": { "kind": "none", "min": "", "max": "" }
        },
        {
            "id": "A2", "group": "页面与通用", "text": "页边距上 30mm、下 25mm、左右 25mm，装订线 10mm，页眉 16mm，页脚 15mm",
            "sources": [{ "doc": "R1", "section": "2.1", "quote": "上边距为：30 mm；下边距25mm；左边距和右边距为：25mm；装订线：10mm；页眉：16mm；页脚：15mm" }],
            "certainty": "explicit", "handling": "auto", "note": "",
            "settings": [
                { "target": "page", "prop": "margin_top", "value": fmt_cm(cqu_spec.page.margins_cm.top) },
                { "target": "page", "prop": "margin_bottom", "value": fmt_cm(cqu_spec.page.margins_cm.bottom) },
                { "target": "page", "prop": "margin_left", "value": fmt_cm(cqu_spec.page.margins_cm.left) },
                { "target": "page", "prop": "margin_right", "value": fmt_cm(cqu_spec.page.margins_cm.right) },
                { "target": "page", "prop": "gutter", "value": fmt_cm(cqu_spec.page.gutter_cm) },
                { "target": "page", "prop": "header_distance", "value": fmt_cm(cqu_spec.page.header_cm) },
                { "target": "page", "prop": "footer_distance", "value": fmt_cm(cqu_spec.page.footer_cm) }
            ],
            "check": { "kind": "none", "min": "", "max": "" }
        },
        {
            "id": "A3", "group": "页面与通用", "text": "正文宋体小四、西文 Times New Roman、固定行距 20 磅、首行缩进 2 字符",
            "sources": [
                { "doc": "R1", "section": "2.4", "quote": "中文字体为宋体、黑体（标题），西文和阿拉伯数字为Times New Roman字体" },
                { "doc": "R1", "section": "2.4", "quote": "行间距设置为固定值20磅" },
                { "doc": "R1", "section": "5.1", "quote": "正文内容每段落首行左缩进2字符" }
            ],
            "certainty": "explicit", "handling": "auto", "note": "",
            "settings": [
                { "target": "body", "prop": "font_east_asia", "value": "宋体" },
                { "target": "body", "prop": "font_latin", "value": "Times New Roman" },
                { "target": "body", "prop": "size", "value": "小四" },
                { "target": "body", "prop": "line_spacing_exact", "value": "20pt" },
                { "target": "body", "prop": "first_line_indent", "value": "2" }
            ],
            "check": { "kind": "none", "min": "", "max": "" }
        },
        {
            "id": "B1", "group": "标题与正文", "text": "一级标题黑体三号居中、换页、段前段后各空一行（20pt）",
            "sources": [
                { "doc": "R1", "section": "5.1", "quote": "一级标题换页，段前、段后空一行" },
                { "doc": "R1", "section": "5.2", "quote": "一级标题，黑体三号，居中" }
            ],
            "certainty": "explicit", "handling": "auto", "note": "空一行按 20 磅固定行距折算为 20pt",
            "settings": [
                { "target": "heading1", "prop": "font_east_asia", "value": "黑体" },
                { "target": "heading1", "prop": "size", "value": "三号" },
                { "target": "heading1", "prop": "align", "value": "center" },
                { "target": "heading1", "prop": "page_break_before", "value": "true" },
                { "target": "heading1", "prop": "space_before", "value": "20pt" },
                { "target": "heading1", "prop": "space_after", "value": "20pt" }
            ],
            "check": { "kind": "none", "min": "", "max": "" }
        },
        {
            "id": "B2", "group": "标题与正文", "text": "二级标题黑体小三居左，段前空一行（紧跟一级标题不空）",
            "sources": [
                { "doc": "R1", "section": "5.1", "quote": "二级标题段前空一行，如二级标题紧跟一级标题，段前无需空行" },
                { "doc": "R1", "section": "5.2", "quote": "二级标题，黑体小三号，居左" }
            ],
            "certainty": "explicit", "handling": "auto", "note": "",
            "settings": [
                { "target": "heading2", "prop": "font_east_asia", "value": "黑体" },
                { "target": "heading2", "prop": "size", "value": "小三" },
                { "target": "heading2", "prop": "align", "value": "left" },
                { "target": "heading2", "prop": "space_before", "value": "20pt" },
                { "target": "heading2", "prop": "tight_after_parent", "value": "true" }
            ],
            "check": { "kind": "none", "min": "", "max": "" }
        },
        {
            "id": "B3", "group": "标题与正文", "text": "三级标题黑体四号居左",
            "sources": [{ "doc": "R1", "section": "5.2", "quote": "三级标题，黑体四号，居左" }],
            "certainty": "explicit", "handling": "auto", "note": "",
            "settings": [
                { "target": "heading3", "prop": "font_east_asia", "value": "黑体" },
                { "target": "heading3", "prop": "size", "value": "四号" },
                { "target": "heading3", "prop": "align", "value": "left" }
            ],
            "check": { "kind": "none", "min": "", "max": "" }
        },
        {
            "id": "C1", "group": "前置部分", "text": "中文摘要 300-500 字",
            "sources": [{ "doc": "R1", "section": "4.4", "quote": "中文摘要一般为300~500汉字，用宋体小四号" }],
            "certainty": "explicit", "handling": "check", "note": "",
            "settings": [],
            "check": { "kind": "abstract_zh_chars", "min": "300", "max": "500" }
        },
        {
            "id": "C2", "group": "前置部分", "text": "关键词 3-5 个",
            "sources": [{ "doc": "R1", "section": "4.5", "quote": "一般每篇论文（设计）应选取3~5个词作为关键词" }],
            "certainty": "explicit", "handling": "check", "note": "",
            "settings": [],
            "check": { "kind": "keywords_count", "min": "3", "max": "5" }
        },
        {
            "id": "D1", "group": "图表公式脚注", "text": "图题表题宋体五号、西文 Times New Roman 五号，居中",
            "sources": [{ "doc": "R1", "section": "5.4.1", "quote": "中文用宋体五号，英文用Times New Roman字体五号" }],
            "certainty": "explicit", "handling": "auto", "note": "",
            "settings": [
                { "target": "caption", "prop": "font_east_asia", "value": "宋体" },
                { "target": "caption", "prop": "size", "value": "五号" },
                { "target": "caption", "prop": "align", "value": "center" }
            ],
            "check": { "kind": "none", "min": "", "max": "" }
        },
        {
            "id": "D2", "group": "图表公式脚注", "text": "表内文字宋体五号，表格用三线表",
            "sources": [{ "doc": "R1", "section": "5.4.2", "quote": "表一般采用三线表格式（有合计时采用四线表）" }],
            "certainty": "explicit", "handling": "auto", "note": "有合计时的四线表需手动调整",
            "settings": [
                { "target": "table_text", "prop": "font_east_asia", "value": "宋体" },
                { "target": "table_text", "prop": "size", "value": "五号" },
                { "target": "table", "prop": "three_line", "value": "true" }
            ],
            "check": { "kind": "none", "min": "", "max": "" }
        },
        {
            "id": "D3", "group": "图表公式脚注", "text": "脚注宋体小五、单倍行距，每页用带圈数字重新编号",
            "sources": [
                { "doc": "R1", "section": "5.4.4", "quote": "以同一页内出现的先后次序单独排序，用①、②、③……依次标示" },
                { "doc": "R1", "section": "5.4.4", "quote": "中文用宋体小五号，英文用Times New Roman字体小五号" }
            ],
            "certainty": "explicit", "handling": "auto", "note": "",
            "settings": [
                { "target": "footnote", "prop": "font_east_asia", "value": "宋体" },
                { "target": "footnote", "prop": "size", "value": "小五" },
                { "target": "footnote", "prop": "line_spacing", "value": "1.0" },
                { "target": "footnote_number", "prop": "format", "value": "circled" },
                { "target": "footnote_number", "prop": "restart", "value": "each_page" }
            ],
            "check": { "kind": "none", "min": "", "max": "" }
        },
        {
            "id": "E1", "group": "页眉页脚", "text": "页眉宋体小五、下有横线；单面左校名右章名，双面偶校名奇章名",
            "sources": [{ "doc": "R1", "section": "2.2", "quote": "打印字号为宋体小五号，页眉之下有一条下划线" }],
            "certainty": "explicit", "handling": "auto", "note": "",
            "settings": [
                { "target": "header_footer", "prop": "font_east_asia", "value": "宋体" },
                { "target": "header_footer", "prop": "size", "value": "小五" },
                { "target": "header", "prop": "rule", "value": "true" }
            ],
            "check": { "kind": "none", "min": "", "max": "" }
        },
        {
            "id": "F1", "group": "参考文献", "text": "参考文献表宋体五号、固定行距 20 磅",
            "sources": [{ "doc": "R1", "section": "6", "quote": "参考文献一般按“顺序编码制”组织" }],
            "certainty": "template", "handling": "auto", "note": "",
            "settings": [
                { "target": "bibliography", "prop": "font_east_asia", "value": "宋体" },
                { "target": "bibliography", "prop": "size", "value": "五号" },
                { "target": "bibliography", "prop": "line_spacing_exact", "value": "20pt" }
            ],
            "check": { "kind": "none", "min": "", "max": "" }
        },
        {
            "id": "F2", "group": "参考文献", "text": "参考文献不少于 15 篇",
            "sources": [{ "doc": "R1", "section": "6", "quote": "理工类不得少于10篇，其他不少于15篇" }],
            "certainty": "explicit", "handling": "check", "note": "",
            "settings": [],
            "check": { "kind": "references_count", "min": "15", "max": "" }
        }
    ]);

    let resolve = |raw: &str| -> Result<(PathBuf, Option<String>), ToolErr> { Ok((PathBuf::from(raw), None)) };
    let ctx = direct_ctx(&studio, &data, &resolve);

    // 1. 核对摘录并保存规范
    let spec_out = tools::spec(
        &json!({ "action": "save", "name": "重庆大学-2023", "docs": req_docs, "requirements": cqu_requirements }),
        &ctx,
        InferredConfirm::List(vec![]),
    )
    .unwrap();
    println!("=== 1. 规范保存 ===\n{}\n", spec_out.text);

    // 2. 草稿和终稿：复制到 local/tmp/p3-real/ 后走 plan(save) + apply（只读原件）
    for (label, thesis_file, plan_file) in [
        ("草稿", "毕业论文_完整稿_1.0.docx", "draft.plan.json"),
        ("终稿", "毕业论文_终稿.docx", "final.plan.json"),
    ] {
        let copy_path = out_root.join(thesis_file);
        fs::copy(src_dir.join(thesis_file), &copy_path).unwrap();
        let old_plan: engine_word::plan::Plan = engine_word::plan::Plan::from_json(&fs::read_to_string(sample_root.join(plan_file)).unwrap()).unwrap();
        let style_map: Vec<Value> = old_plan.style_map.iter().map(|(from, to)| json!({ "from": from, "to": to.to_lowercase(), "reason": "样本计划" })).collect();
        let para_rules: Vec<Value> = old_plan.paragraph_rules.iter().map(|r| json!({ "pattern": r.pattern, "max_chars": r.max_chars.unwrap_or(0), "style": r.style.to_lowercase(), "reason": "样本计划" })).collect();
        let protect: Vec<Value> = old_plan.protect_sections.iter().map(|s| json!({ "section": s, "reason": "样本保护分节" })).collect();
        let draft = json!({
            "summary": old_plan.name,
            "style_map": style_map,
            "paragraph_rules": para_rules,
            "protect_sections": protect,
            "layout": { "front_start": 0, "body_start": 0, "back_start": 0, "reason": "" },
            "skip_tables": [],
            "observations": []
        });
        let plan_out = tools::plan(&json!({ "action": "save", "thesis": copy_path.display().to_string(), "sha256": read_thesis(&copy_path).unwrap().sha256, "spec": "重庆大学-2023", "draft": draft }), &ctx).unwrap();
        println!("=== 2. {label} 计划 ===\n{}\n", plan_out.text);
        let plan_id = plan_out.data["plan"].as_str().unwrap().to_string();
        let apply_out = tools::apply_plan(&json!({ "plan": plan_id }), &ctx).unwrap();
        println!("=== 3. {label} 应用 ===\n{}\n", apply_out.text);
        assert_eq!(apply_out.data["delivered"], true);
        assert_eq!(apply_out.data["fidelityProblems"], 0);
    }
}

/// 论文是 Pith 存的副本（数据目录、Studio 的 Sources/、Library/）时，新文件写进 Studio/Projects/Formatted/，不放回存原件的地方
#[test]
fn output_goes_to_projects_when_the_thesis_is_a_stored_copy() {
    let dir = std::env::temp_dir().join(format!("pith-format-out-{}", crate::common::new_uid().unwrap()));
    let data = dir.join("data");
    let studio = Studio::new(data.join("Studio"));
    for d in [studio.sources(), studio.library(), studio.projects().join("论文"), data.join("kb")] {
        std::fs::create_dir_all(d).unwrap();
    }
    let resolve = |_: &str| -> Result<(std::path::PathBuf, Option<String>), tools::ToolErr> { unreachable!() };
    let ctx = tools::PathCtx { stop: &crate::notes::NEVER, studio: &studio, data_dir: &data, resolve: &resolve, studio_only: false, check_write: &|_| Ok(()), in_project: &|_| true };
    let to = |p: std::path::PathBuf| tools::out_dir(&ctx, &p.join("论文.docx"));
    let projects = studio.projects().join("Formatted");
    assert_eq!(to(studio.sources()), projects);
    assert_eq!(to(studio.library()), projects);
    for rel in ["sources", "LIBRARY", ".pith", "Projects/.Pith"] {
        assert_eq!(to(studio.root.join(rel)), projects);
    }
    assert_eq!(to(data.join("kb")), projects);
    assert_eq!(to(studio.projects().join("论文")), studio.projects().join("论文"));
    // 附进对话的：在项目里就写旁边，在外面（桌面）的不往那儿写
    assert_eq!(to(dir.join("Desktop")), dir.join("Desktop"));
    let ctx = tools::PathCtx { in_project: &|_| false, ..ctx };
    assert_eq!(tools::out_dir(&ctx, &dir.join("Desktop/论文.docx")), projects);
    assert_eq!(tools::out_dir(&ctx, &studio.projects().join("论文/论文.docx")), studio.projects().join("论文"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn chinese_spec_folders_are_renamed_without_overwriting() {
    let (_dir, studio, _data) = make_studio("format-rename-folders");
    let skill = studio.skills().join("pith-format");
    let put = |rel: &str, body: &str| {
        let p = skill.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    };
    put("规范/甲.json", "旧甲");
    put("规范/.回收站/x/丙.json", "丙");
    store::rename_folders(&studio).unwrap();
    assert!(!skill.join("规范").exists());
    assert_eq!(fs::read_to_string(skill.join("specs/甲.json")).unwrap(), "旧甲");
    assert_eq!(fs::read_to_string(skill.join("specs/.trash/x/丙.json")).unwrap(), "丙");
    // 两边都有：同名的不盖，别的挪过来
    put("规范/甲.json", "又一份");
    put("规范/乙.json", "乙");
    store::rename_folders(&studio).unwrap();
    assert_eq!(fs::read_to_string(skill.join("specs/甲.json")).unwrap(), "旧甲");
    assert_eq!(fs::read_to_string(skill.join("规范/甲.json")).unwrap(), "又一份");
    assert_eq!(fs::read_to_string(skill.join("specs/乙.json")).unwrap(), "乙");
}

#[test]
fn applying_rechecks_project_mount_and_write_access() {
    use crate::project::read::Files;

    let (dir, studio, data) = make_studio("format-project-access");
    let home = dir.join("project");
    let mount = dir.join("mounted");
    fs::create_dir(&home).unwrap();
    fs::create_dir(&mount).unwrap();
    let home = home.canonicalize().unwrap();
    let mount = mount.canonicalize().unwrap();
    let thesis = write_thesis(&mount, "论文.docx", fixture::build_real_like());
    let saved = SavedSpec { name: "规范".into(), saved_at: String::new(), docs: vec![], requirements: sample_reqs(), problems: vec![], legacy_id: None };
    store::save_spec(&studio, &saved, &crate::notes::NEVER).unwrap();
    let make_plan = |files: &Files| {
        let resolve = |raw: &str| files.resolve(raw).map(|p| (p, None)).map_err(ToolErr::Rejected);
        let ctx = direct_ctx(&studio, &data, &resolve);
        tools::plan(&json!({"action":"save", "thesis": thesis, "spec":"规范",
            "sha256": read_thesis(&thesis).unwrap().sha256, "draft":{}}), &ctx).unwrap().data["plan"].clone()
    };
    let plan = make_plan(&Files::new(vec![(home.clone(), true), (mount.clone(), true)]));
    for folders in [vec![(home.clone(), true)], vec![(home.clone(), true), (mount.clone(), false)]] {
        let files = Files::new(folders);
        let resolve = |raw: &str| files.resolve(raw).map(|p| (p, None)).map_err(ToolErr::Rejected);
        let check_write = |out: &Path| files.resolve_write(&out.to_string_lossy()).map(|_| ()).map_err(ToolErr::Rejected);
        let ctx = PathCtx { check_write: &check_write, ..direct_ctx(&studio, &data, &resolve) };
        let error = tools::apply_plan(&json!({"plan":plan}), &ctx).unwrap_err();
        assert!(error.to_string().contains("项目的文件夹") || error.to_string().contains("只读"), "{error}");
        assert_eq!(fs::read_dir(&mount).unwrap().count(), 1);
    }
}

#[test]
fn applying_never_follows_links_in_output_or_numbered_originals() {
    use std::os::unix::fs::symlink;

    let (dir, studio, data) = make_studio("format-linked-dirs");
    let outside = dir.join("outside");
    fs::create_dir(&outside).unwrap();
    let thesis = write_thesis(&studio.sources(), "论文.docx", fixture::build_real_like());
    let saved = SavedSpec { name: "规范".into(), saved_at: String::new(), docs: vec![], requirements: sample_reqs(), problems: vec![], legacy_id: None };
    store::save_spec(&studio, &saved, &crate::notes::NEVER).unwrap();
    let resolve = |raw: &str| tools::resolve_original(&studio, studio.root.join(raw), &[studio.sources(), studio.library()]);
    let ctx = PathCtx { studio_only: true, ..direct_ctx(&studio, &data, &resolve) };
    let p = tools::plan(&json!({"action":"save", "thesis":"Sources/论文.docx", "spec":"规范",
        "sha256":read_thesis(&thesis).unwrap().sha256, "draft":{}}), &ctx).unwrap();
    let apply = json!({"plan":p.data["plan"]});

    let other = outside.join("同大小.docx");
    fs::copy(&thesis, &other).unwrap();
    let link = studio.library().join("链接.docx");
    symlink(&other, &link).unwrap();
    assert!(resolve("Library/链接.docx").is_err());
    assert!(tools::resolve_original(&studio, thesis.clone(), &[studio.library()]).is_err());

    let nested = studio.projects().join("Formatted");
    fs::create_dir_all(studio.decks()).unwrap();
    symlink(studio.decks(), &nested).unwrap();
    assert!(tools::apply_plan(&apply, &ctx).unwrap_err().to_string().contains("Decks"));
    assert_eq!(fs::read_dir(studio.decks()).unwrap().count(), 0);
    fs::remove_file(&nested).unwrap();
    symlink(&outside, &nested).unwrap();
    assert!(tools::apply_plan(&apply, &ctx).unwrap_err().to_string().contains("输出目录"));
    fs::remove_file(&nested).unwrap();
    fs::remove_dir(studio.projects()).unwrap();
    symlink(&outside, studio.projects()).unwrap();
    assert!(tools::apply_plan(&apply, &ctx).unwrap_err().to_string().contains("输出目录"));
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
}

#[test]
fn letter_legal_and_unrequested_direct_properties_survive_remapping() {
    let (_dir, studio, data) = make_studio("format-direct-para");
    let mut pkg = fixture::build();
    let xml = pkg.get_str("word/document.xml").unwrap();
    let xml = xml.replacen("<w:body>", r#"<w:body><w:p><w:pPr><w:pStyle w:val="Normal"/><w:spacing w:before="60" w:after="100" w:line="490" w:lineRule="exact"/><w:jc w:val="center"/></w:pPr><w:r><w:t>中心封面</w:t></w:r></w:p>"#, 1)
        .replacen("<w:r><w:drawing>", "<w:r><w:t>这里同时有图和正文</w:t><w:drawing>", 1);
    assert!(xml.contains("中心封面") && xml.contains("这里同时有图和正文"));
    pkg.set("word/document.xml", xml.into_bytes());
    let thesis = write_thesis(&studio.projects(), "论文.docx", pkg.clone());
    let doc = write_sample_spec_doc(&studio);
    let resolve = |raw: &str| Ok((PathBuf::from(raw), None));
    let ctx = direct_ctx(&studio, &data, &resolve);
    for (paper, short, long) in [("Letter", 12240, 15840), ("Legal", 12240, 20160)] {
        let spec = json!({"action":"save", "name":paper, "docs":[doc], "requirements":[
            {"id":"A1","group":"页面","text":"页面","certainty":"explicit","handling":"auto",
             "sources":[{"doc":"R1","quote":"页边距：上 30 mm，下 25 mm"}],
             "settings":[{"target":"page","prop":"paper","value":paper},
                         {"target":"heading 1","prop":"size","value":18},
                         {"target":"heading1","prop":"line_spacing","value":"1.5"},
                         {"target":"figure","prop":"align","value":"center"}]},
            {"id":"B1","group":"摘要","text":"推断检查","certainty":"inferred","handling":"check",
             "check":{"kind":"abstract_zh_chars","max":5}}
        ]});
        tools::spec(&spec, &ctx, InferredConfirm::List(vec![])).unwrap();
        let old = read_thesis(&thesis).unwrap();
        let out = tools::plan(&json!({"action":"save", "thesis":thesis, "spec":paper, "sha256":old.sha256,
            "draft":{"paragraph_rules":[{"pattern":"^中心封面$", "style":"heading1"}]}}), &ctx).unwrap();
        let mix = out.data["mixedParagraphs"][0].as_u64().unwrap() as usize;
        let applied = tools::apply_plan(&json!({"plan":out.data["plan"]}), &ctx).unwrap();
        assert_eq!(applied.data["fidelityProblems"], 0);
        assert_eq!(applied.data["specFailed"], 0, "{}", applied.text);
        assert_eq!(applied.data["checks"], json!([]), "未启用的推断检查不运行");
        let result = Package::read(&fs::read(applied.data["outputPath"].as_str().unwrap()).unwrap()).unwrap();
        let after = outline::read(&result).unwrap();
        assert!(after.sections.iter().all(|s| (s.width_twips, s.height_twips) == (short, long)
            || (s.width_twips, s.height_twips) == (long, short)));
        assert_eq!(after.paragraphs[0].align.as_deref(), Some("center"));
        assert!(after.paragraphs[0].style.eq_ignore_ascii_case("heading 1"));
        assert_eq!(after.paragraphs[mix - 1].style, old.outline.paragraphs[mix - 1].style);
        assert!(fs::read_to_string(applied.data["reportPath"].as_str().unwrap()).unwrap().contains(&format!("图文同段：¶{mix}")));
        let xml = result.get_str("word/document.xml").unwrap();
        let rendered = roxmltree::Document::parse(&xml).unwrap();
        let spacing = rendered.descendants().find(|n| n.has_tag_name((engine_word::NS_W, "spacing"))).unwrap();
        assert_eq!(spacing.attribute((engine_word::NS_W, "before")), Some("60"));
        assert_eq!(spacing.attribute((engine_word::NS_W, "after")), Some("100"));
        assert_eq!(spacing.attribute((engine_word::NS_W, "line")), None);

        // 模拟引擎再次误删直接对齐，独立核对必须抓出来。
        let mut edited = result.clone();
        let (saved, assembled) = store::load_spec(&studio, paper).unwrap();
        let plan = store::load_plan(&data, out.data["plan"].as_str().unwrap()).unwrap().draft.to_plan(&saved.name).unwrap();
        let policy = super::paragraphs::DirectFormatting::apply(&pkg, &mut edited, &old.outline, &plan, &assembled, &Default::default(), &Default::default()).unwrap();
        let corrupt = edited.get_str("word/document.xml").unwrap().replacen(r#"<w:jc w:val="center"/>"#, "", 1);
        edited.set("word/document.xml", corrupt.into_bytes());
        assert!(policy.verify(&pkg, &edited).unwrap().0.iter().any(|p| p.kind == "段落直接格式"));
    }
}

#[test]
fn saving_rejects_unspecified_auto_and_reads_numeric_values() {
    let raw = json!([{"id":"A1","group":"正文","text":"字号","certainty":"unspecified","handling":"auto",
        "settings":[{"target":"normal","prop":"size","value":18}]}]);
    let requirements = serde_json::from_value(raw).unwrap();
    assert!(validate_requirements(requirements, &sample_docs()).unwrap_err().contains("certainty=unspecified"));

    // 报错指明第几条、哪个字段、可选值；布尔值也收
    let (_dir, studio, data) = make_studio("format-save-errors");
    let doc = write_sample_spec_doc(&studio);
    let ctx = direct_ctx(&studio, &data, &|raw| Ok((PathBuf::from(raw), None)));
    let req = |settings: Value| json!({"id":"A1","group":"标题","text":"标题","certainty":"explicit","handling":"auto",
        "sources":[{"doc":"R1","quote":"页边距：上 30 mm，下 25 mm"}],"settings":settings});
    let save = |reqs: Value| tools::spec(&json!({"action":"save","name":"报错","docs":[doc],"requirements":reqs}), &ctx, InferredConfirm::List(vec![]));
    let error = save(json!([req(json!([])), {"id":"A2","settings":[{"target":"body","prop":"size","value":"小四","unit":"pt"}]}])).unwrap_err().to_string();
    assert!(error.contains("requirements[2]（A2）") && error.contains("unit"), "{error}");
    let error = save(json!([req(json!([{"target":"正文","prop":"size","value":"小四"}]))])).unwrap_err().to_string();
    assert!(error.contains("target「正文」") && error.contains("heading1"), "{error}");
    let error = save(json!([req(json!([{"target":"body","prop":"margin_top_cm","value":"2"}]))])).unwrap_err().to_string();
    assert!(error.contains("prop「margin_top_cm」") && error.contains("line_spacing"), "{error}");
    save(json!([req(json!([{"target":"heading 1","prop":"bold","value":true}, {"target":"heading 1","prop":"size","value":18}]))])).unwrap();
    let (saved, assembled) = store::load_spec(&studio, "报错").unwrap();
    assert_eq!(saved.requirements[0].settings[0].target, "heading1");
    assert!(assembled.lines.iter().any(|l| l.target == "heading1" && l.prop == "bold" && l.requirement.is_some()));
}

#[test]
fn concurrent_spec_edits_keep_both_changes() {
    let (_dir, studio, data) = make_studio("format-concurrent-spec");
    let spec = SavedSpec { name: "规范".into(), saved_at: String::new(), docs: vec![], requirements: sample_reqs(), problems: vec![], legacy_id: None };
    store::save_spec(&studio, &spec, &crate::notes::NEVER).unwrap();
    let ids = [spec.requirements[0].id.clone(), spec.requirements[1].id.clone()];
    let ready = std::sync::Barrier::new(ids.len());
    std::thread::scope(|scope| {
        for id in &ids {
            let (studio, data, ready) = (&studio, &data, &ready);
            scope.spawn(move || {
                let ctx = direct_ctx(studio, data, &|_| unreachable!());
                ready.wait();
                tools::spec(&json!({"action":"set","name":"规范","requirement":id,"enabled":false}), &ctx, InferredConfirm::List(vec![])).unwrap();
            });
        }
    });
    let (saved, _) = store::load_spec(&studio, "规范").unwrap();
    assert!(saved.requirements.iter().filter(|r| ids.contains(&r.id)).all(|r| !r.enabled));
}

/// 规范没规定的直接格式不改：封面式的居中、署名居右整段保留；规定了的属性只去掉旧覆盖，其余照留
#[test]
fn applying_keeps_direct_formatting_the_spec_does_not_mention() {
    let (_dir, studio, data) = make_studio("format-direct-keep");
    let mut pkg = fixture::build();
    let paras = concat!(
        r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:sz w:val="44"/></w:rPr><w:t>居中题名</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:jc w:val="right"/></w:pPr><w:r><w:t>委员签名</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/><w:jc w:val="left"/></w:pPr>"#,
        r#"<w:r><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:eastAsia="楷体"/><w:color w:val="FF0000"/></w:rPr><w:t>旧覆盖正文</w:t></w:r></w:p>"#,
    );
    let xml = pkg.get_str("word/document.xml").unwrap().replacen("<w:body>", &format!("<w:body>{paras}"), 1);
    pkg.set("word/document.xml", xml.into_bytes());
    let thesis = write_thesis(&studio.projects(), "论文.docx", pkg);
    let doc = write_sample_spec_doc(&studio);
    let resolve = |raw: &str| Ok((PathBuf::from(raw), None));
    let ctx = direct_ctx(&studio, &data, &resolve);
    tools::spec(&json!({"action":"save", "name":"正文", "docs":[doc], "requirements":[
        {"id":"A1","group":"正文","text":"正文","certainty":"explicit","handling":"auto",
         "sources":[{"doc":"R1","quote":"页边距：上 30 mm，下 25 mm"}],
         "settings":[{"target":"body","prop":"align","value":"both"},
                     {"target":"body","prop":"line_spacing","value":"1.5"},
                     {"target":"body","prop":"size","value":12},
                     {"target":"normal","prop":"font_latin","value":"Times New Roman"}]}
    ]}), &ctx, InferredConfirm::List(vec![])).unwrap();
    let sha = read_thesis(&thesis).unwrap().sha256;
    let plan = tools::plan(&json!({"action":"save", "thesis":thesis, "spec":"正文", "sha256":sha, "draft":{}}), &ctx).unwrap();
    let applied = tools::apply_plan(&json!({"plan":plan.data["plan"]}), &ctx).unwrap();
    assert_eq!(applied.data["fidelityProblems"], 0, "{}", applied.text);
    assert_eq!(applied.data["specFailed"], 0, "{}", applied.text);
    assert!(fs::read_to_string(applied.data["reportPath"].as_str().unwrap()).unwrap().contains("整段保留：¶1、¶2"));

    let result = Package::read(&fs::read(applied.data["outputPath"].as_str().unwrap()).unwrap()).unwrap();
    let xml = result.get_str("word/document.xml").unwrap();
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let w = engine_word::NS_W;
    let ps: Vec<_> = doc.descendants().filter(|n| n.has_tag_name((w, "p"))).take(3).collect();
    fn attr(p: roxmltree::Node, path: &[&str], a: &str) -> Option<String> {
        let w = engine_word::NS_W;
        path.iter().try_fold(p, |n, name| n.descendants().find(|c| c.has_tag_name((w, *name))))
            .and_then(|n| n.attribute((w, a))).map(str::to_string)
    }
    assert_eq!(attr(ps[0], &["pPr", "jc"], "val").as_deref(), Some("center"));
    assert_eq!(attr(ps[0], &["r", "sz"], "val").as_deref(), Some("44"), "居中题名的字号也留着");
    assert_eq!(attr(ps[1], &["pPr", "jc"], "val").as_deref(), Some("right"));
    // 第三段：规定了的对齐、行距、西文字体、字号去掉旧覆盖；没规定的段后、中文字体、颜色照留
    assert_eq!(attr(ps[2], &["pPr", "jc"], "val"), None);
    assert_eq!(attr(ps[2], &["pPr", "spacing"], "line"), None);
    assert_eq!(attr(ps[2], &["pPr", "spacing"], "after").as_deref(), Some("160"));
    assert_eq!(attr(ps[2], &["r", "rFonts"], "ascii"), None);
    assert_eq!(attr(ps[2], &["r", "rFonts"], "eastAsia").as_deref(), Some("楷体"));
    assert_eq!(attr(ps[2], &["r", "color"], "val").as_deref(), Some("FF0000"));
}

/// 对话里的推断卡走真闸门：「取消」和没回答就说别的都不存；「确认」零勾选只存明文、推断项关着
#[test]
fn chat_inferred_card_cancel_and_confirm_through_the_gate() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};

    use crate::chat::run::{LiveView, Signal, Slot};
    use crate::harness::ask::Answer;
    use crate::harness::tools::Env;

    let dir = temp_dir("format-chat-card");
    let state = crate::AppState::init(crate::paths::DataPaths::new(dir.join("data")));
    let studio = state.studio();
    fs::write(studio.projects().join("规范.txt"), include_str!("../../fixtures/agent/示例规范.txt")).unwrap();
    let toolbox = crate::harness::tools::Toolbox::for_chat(false);
    let view = Arc::new(Mutex::new(LiveView::default()));
    let slot: Slot = Arc::new(Mutex::new(None));
    let cancel = AtomicBool::new(false);
    let env = crate::chat::env::ChatEnv {
        state: &state,
        app: None,
        conversation: Some("c1".into()),
        cancel: &cancel,
        backfill: Box::new(|| {}),
        make_web: Box::new(|_| unreachable!()),
        web: OnceLock::new(),
        silent_web: OnceLock::new(),
        make_engine: Box::new(|| unreachable!()),
        engine: OnceLock::new(),
        project: None,
        files: None,
        gate: Some(crate::chat::env::ChatGate { conv: "c1".into(), view: view.clone(), signal: slot.clone(), message: Mutex::new(None), label: "测试".into(), toolbox: &toolbox, earlier: Default::default() }),
        undo: None,
        pen: Mutex::new(None),
        file_write: Default::default(),
        deck_entries: Default::default(),
        title: String::new(),
    };
    let reqs = json!([
        {"id":"A1","group":"页面","text":"A4 纸","sources":[{"doc":"R1","quote":"页边距：上 30 mm，下 25 mm"}],
         "certainty":"explicit","handling":"auto","settings":[{"target":"page","prop":"paper","value":"A4"}]},
        {"id":"B1","group":"正文","text":"推断正文小四","sources":[],"certainty":"inferred","handling":"auto",
         "settings":[{"target":"body","prop":"size","value":"小四"}]}
    ]);
    let save = |name: &str, signal: Signal| {
        std::thread::scope(|s| {
            let run = s.spawn(|| env.pith("pith_format_spec", &json!({"action":"save","name":name,"docs":["Projects/规范.txt"],"requirements":reqs}), true, "mock").map(|o| o.text).map_err(|e| crate::pith_tools::error_text(&e)));
            for _ in 0..500 {
                if view.lock().unwrap().ask.is_some() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let card = view.lock().unwrap().ask.clone().expect("推断卡没挂出来");
            assert_eq!(card.tool, "pith_format_spec");
            assert_eq!(card.changes.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["B1"]);
            *slot.lock().unwrap() = Some(signal);
            run.join().unwrap()
        })
    };
    let skipped = Answer { kind: "change".into(), skipped: true, ..Default::default() };
    assert!(save("取消", Signal::Answer(skipped)).unwrap_err().contains("未保存"));
    assert!(matches!(store::load_spec(&studio, "取消"), Err(SpecLoadError::NotFound(_))));

    assert!(save("没回答", Signal::Retire).unwrap_err().contains("取消"), "整回停了，报成取消");
    assert!(cancel.swap(false, Ordering::SeqCst), "没回答就说别的：这一回跟着停");
    assert!(matches!(store::load_spec(&studio, "没回答"), Err(SpecLoadError::NotFound(_))));

    let none = Answer { kind: "change".into(), ..Default::default() };
    assert!(save("零勾选", Signal::Answer(none)).unwrap().contains("已保存"));
    let (saved, _) = store::load_spec(&studio, "零勾选").unwrap();
    let enabled = |id: &str| saved.requirements.iter().find(|r| r.id == id).unwrap().enabled;
    assert_eq!((enabled("A1"), enabled("B1")), (true, false));
}

// ---------- 直接格式：前置部分、有意排的段落、run 对不上、图文同段的样式 ----------

/// 正文规范：对齐、行距、字号、西文字体都规定了；图片段落居中
fn save_body_spec(studio: &Studio, ctx: &PathCtx<'_>, name: &str) {
    let doc = write_sample_spec_doc(studio);
    tools::spec(&json!({"action":"save", "name":name, "docs":[doc], "requirements":[
        {"id":"A1","group":"正文","text":"正文","certainty":"explicit","handling":"auto",
         "sources":[{"doc":"R1","quote":"页边距：上 30 mm，下 25 mm"}],
         "settings":[{"target":"body","prop":"align","value":"both"},
                     {"target":"body","prop":"line_spacing","value":"1.5"},
                     {"target":"body","prop":"size","value":12},
                     {"target":"normal","prop":"font_latin","value":"Times New Roman"},
                     {"target":"figure","prop":"align","value":"center"}]}
    ]}), ctx, InferredConfirm::List(vec![])).unwrap();
}

fn insert_at_body_start(pkg: &mut Package, paras: &str) {
    let xml = pkg.get_str("word/document.xml").unwrap().replacen("<w:body>", &format!("<w:body>{paras}"), 1);
    pkg.set("word/document.xml", xml.into_bytes());
}

pub(super) fn w_attr(p: roxmltree::Node, path: &[&str], a: &str) -> Option<String> {
    let w = engine_word::NS_W;
    path.iter().try_fold(p, |n, name| n.descendants().find(|c| c.has_tag_name((w, *name))))
        .and_then(|n| n.attribute((w, a))).map(str::to_string)
}

pub(super) fn with_paragraphs<T>(pkg: &Package, f: impl FnOnce(&[roxmltree::Node]) -> T) -> T {
    let xml = pkg.get_str("word/document.xml").unwrap();
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let ps: Vec<_> = doc.descendants().filter(|n| n.has_tag_name((engine_word::NS_W, "p"))).collect();
    f(&ps)
}

/// 应用排版后读回结果包，并照存下的规范和计划重建 `DirectFormatting` 需要的计划和合成规范
fn plan_apply(ctx: &PathCtx<'_>, data: &Path, studio: &Studio, thesis: &Path, spec: &str, draft: Value) -> (Value, Package, engine_word::plan::Plan, extract::Assembled) {
    let sha = read_thesis(thesis).unwrap().sha256;
    let plan = tools::plan(&json!({"action":"save", "thesis":thesis, "spec":spec, "sha256":sha, "draft":draft}), ctx).unwrap();
    let applied = tools::apply_plan(&json!({"plan":plan.data["plan"]}), ctx).unwrap();
    let result = Package::read(&fs::read(applied.data["outputPath"].as_str().unwrap()).unwrap()).unwrap();
    let (saved, assembled) = store::load_spec(studio, spec).unwrap();
    let plan = store::load_plan(data, plan.data["plan"].as_str().unwrap()).unwrap().draft.to_plan(&saved.name).unwrap();
    (applied.data, result, plan, assembled)
}

/// 计划只给了正文起点：之前的封面、声明照封面处理，规范规定了的属性也不去掉；
/// 核对自己判断，模拟应用误删了封面上的直接行距，必须报丢失
#[test]
fn front_matter_before_body_start_keeps_direct_formatting() {
    let (_dir, studio, data) = make_studio("format-direct-front");
    let mut pkg = fixture::build();
    insert_at_body_start(&mut pkg, concat!(
        r#"<w:p><w:pPr><w:spacing w:line="480" w:lineRule="auto"/></w:pPr><w:r><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial"/></w:rPr><w:t>某某大学硕士学位论文</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:spacing w:line="400" w:lineRule="auto"/><w:jc w:val="left"/></w:pPr><w:r><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial"/><w:sz w:val="24"/></w:rPr><w:t>独创性声明：本人郑重声明。</w:t></w:r></w:p>"#,
    ));
    let thesis = write_thesis(&studio.projects(), "论文.docx", pkg.clone());
    let resolve = |raw: &str| Ok((PathBuf::from(raw), None));
    let ctx = direct_ctx(&studio, &data, &resolve);
    save_body_spec(&studio, &ctx, "正文");
    let old = read_thesis(&thesis).unwrap();
    let body = old.outline.paragraphs.iter().rfind(|p| p.text.trim() == "第一章 绪论").unwrap().index;
    let control = old.outline.paragraphs.iter().find(|p| p.text.starts_with("政治效能感")).unwrap().index;
    assert!(body > 2 && control > body);
    let (applied, result, plan, assembled) = plan_apply(&ctx, &data, &studio, &thesis, "正文", json!({"layout":{"body_start":body}}));
    assert!(plan.layout.front_start.is_none() && plan.layout.body_start.is_some());
    assert_eq!(applied["fidelityProblems"], 0);
    with_paragraphs(&result, |ps| {
        assert_eq!(w_attr(ps[0], &["pPr", "spacing"], "line").as_deref(), Some("480"));
        assert_eq!(w_attr(ps[0], &["r", "rFonts"], "ascii").as_deref(), Some("Arial"));
        assert_eq!(w_attr(ps[1], &["pPr", "spacing"], "line").as_deref(), Some("400"));
        assert_eq!(w_attr(ps[1], &["pPr", "jc"], "val").as_deref(), Some("left"));
        assert_eq!(w_attr(ps[1], &["r", "sz"], "val").as_deref(), Some("24"));
        // 正文起点之后照常去掉旧覆盖
        let c = ps[control - 1];
        assert_eq!(w_attr(c, &["pPr", "spacing"], "line"), None);
        assert_eq!(w_attr(c, &["r", "rFonts"], "ascii"), None);
        assert_eq!(w_attr(c, &["r", "color"], "val").as_deref(), Some("1F4E79"));
    });

    let mut edited = result.clone();
    let policy = super::paragraphs::DirectFormatting::apply(&pkg, &mut edited, &old.outline, &plan, &assembled, &Default::default(), &Default::default()).unwrap();
    let (problems, check, _) = policy.verify(&pkg, &edited).unwrap();
    assert!(problems.is_empty() && check.ok, "{problems:?} {}", check.detail);
    let xml = edited.get_str("word/document.xml").unwrap();
    assert!(xml.contains(r#"w:line="480""#));
    edited.set("word/document.xml", xml.replacen(r#"w:line="480""#, "", 1).into_bytes());
    let (problems, _, _) = policy.verify(&pkg, &edited).unwrap();
    assert!(problems.iter().any(|p| p.detail == "第 1 段的 spacing 丢失或改变"), "{problems:?}");
}

/// 正文角色的段落：分散对齐、居左但直接字号大的封面行也整段保留
#[test]
fn distributed_and_large_direct_size_lines_are_kept_whole() {
    let (_dir, studio, data) = make_studio("format-direct-display");
    let mut pkg = fixture::build();
    insert_at_body_start(&mut pkg, concat!(
        r#"<w:p><w:pPr><w:spacing w:line="480" w:lineRule="auto"/><w:jc w:val="distribute"/></w:pPr><w:r><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial"/></w:rPr><w:t>学位论文</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:spacing w:line="480" w:lineRule="auto"/></w:pPr><w:r><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial"/><w:sz w:val="44"/></w:rPr><w:t>论文题目</w:t></w:r></w:p>"#,
    ));
    let thesis = write_thesis(&studio.projects(), "论文.docx", pkg);
    let resolve = |raw: &str| Ok((PathBuf::from(raw), None));
    let ctx = direct_ctx(&studio, &data, &resolve);
    save_body_spec(&studio, &ctx, "正文");
    let control = read_thesis(&thesis).unwrap().outline.paragraphs.iter().find(|p| p.text.starts_with("政治效能感")).unwrap().index;
    let (applied, result, _, _) = plan_apply(&ctx, &data, &studio, &thesis, "正文", json!({}));
    assert_eq!(applied["fidelityProblems"], 0);
    assert!(fs::read_to_string(applied["reportPath"].as_str().unwrap()).unwrap().contains("整段保留：¶1、¶2"));
    with_paragraphs(&result, |ps| {
        assert_eq!(w_attr(ps[0], &["pPr", "jc"], "val").as_deref(), Some("distribute"));
        assert_eq!(w_attr(ps[0], &["pPr", "spacing"], "line").as_deref(), Some("480"));
        assert_eq!(w_attr(ps[0], &["r", "rFonts"], "ascii").as_deref(), Some("Arial"));
        assert_eq!(w_attr(ps[1], &["r", "sz"], "val").as_deref(), Some("44"));
        assert_eq!(w_attr(ps[1], &["pPr", "spacing"], "line").as_deref(), Some("480"));
        assert_eq!(w_attr(ps[1], &["r", "rFonts"], "ascii").as_deref(), Some("Arial"));
        assert_eq!(w_attr(ps[control - 1], &["r", "sz"], "val"), None, "正文的旧字号照常去掉");
    });
}

/// 引擎拆开了 run：按文字对齐照样去掉旧覆盖并核对；文字对不上的报「未核对」，不判通过
#[test]
fn run_count_changes_are_aligned_by_text_or_reported_unchecked() {
    let (_dir, studio, data) = make_studio("format-direct-runs");
    let pkg = fixture::build();
    let thesis = write_thesis(&studio.projects(), "论文.docx", pkg.clone());
    let resolve = |raw: &str| Ok((PathBuf::from(raw), None));
    let ctx = direct_ctx(&studio, &data, &resolve);
    save_body_spec(&studio, &ctx, "正文");
    let old = read_thesis(&thesis).unwrap();
    let control = old.outline.paragraphs.iter().find(|p| p.text.starts_with("政治效能感")).unwrap().index;
    let (_, _, plan, assembled) = plan_apply(&ctx, &data, &studio, &thesis, "正文", json!({}));
    let xml = pkg.get_str("word/document.xml").unwrap();
    let piece = r#"<w:t xml:space="preserve">政治效能感（</w:t>"#;
    assert!(xml.contains(piece));
    let rpr = r#"<w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:eastAsia="PingFang SC"/><w:color w:val="1F4E79"/><w:sz w:val="21"/><w:szCs w:val="21"/></w:rPr>"#;
    assert!(xml.contains(&format!("<w:r>{rpr}{piece}")));
    use super::paragraphs::DirectFormatting;

    // 一个 run 拆成两个，各带原来的直接格式
    let mut split = pkg.clone();
    split.set("word/document.xml", xml.replacen(piece, &format!(r#"<w:t xml:space="preserve">政治效</w:t></w:r><w:r>{rpr}<w:t xml:space="preserve">能感（</w:t>"#), 1).into_bytes());
    let policy = DirectFormatting::apply(&pkg, &mut split, &old.outline, &plan, &assembled, &Default::default(), &Default::default()).unwrap();
    with_paragraphs(&split, |ps| {
        let runs: Vec<_> = ps[control - 1].children().filter(|n| n.has_tag_name((engine_word::NS_W, "r"))).take(2).collect();
        for r in runs {
            assert_eq!(w_attr(r, &["rFonts"], "ascii"), None);
            assert_eq!(w_attr(r, &["sz"], "val"), None);
            assert_eq!(w_attr(r, &["rFonts"], "eastAsia").as_deref(), Some("PingFang SC"));
            assert_eq!(w_attr(r, &["color"], "val").as_deref(), Some("1F4E79"));
        }
    });
    let (problems, check, _) = policy.verify(&pkg, &split).unwrap();
    assert!(problems.is_empty() && check.ok, "{problems:?} {}", check.detail);
    // 拆开的后一半丢了规范没规定的颜色：要报丢失
    let out = split.get_str("word/document.xml").unwrap();
    let at = out.find("能感（").unwrap();
    let color = out[..at].rfind(r#"<w:color w:val="1F4E79"/>"#).unwrap();
    let mut lost = split.clone();
    lost.set("word/document.xml", format!("{}{}", &out[..color], &out[color + r#"<w:color w:val="1F4E79"/>"#.len()..]).into_bytes());
    let (problems, _, _) = policy.verify(&pkg, &lost).unwrap();
    assert!(problems.iter().any(|p| p.detail == format!("第 {control} 段第 1 个 run 的 color 丢失或改变")), "{problems:?}");

    // 文字变了、run 对不上：如实报未核对
    let mut changed = pkg.clone();
    changed.set("word/document.xml", xml.replacen(piece, r#"<w:t xml:space="preserve">政治效能感(</w:t>"#, 1).into_bytes());
    let policy = DirectFormatting::apply(&pkg, &mut changed, &old.outline, &plan, &assembled, &Default::default(), &Default::default()).unwrap();
    let (_, check, unchecked) = policy.verify(&pkg, &changed).unwrap();
    assert!(unchecked > 0 && check.detail.contains("未核对") && check.detail.contains(&format!("¶{control}")), "{}", check.detail);
}

/// 图文同段退回时留着原来的 pStyle；计划明文给它改了样式的才照计划
#[test]
fn mixed_figure_paragraphs_keep_their_own_style() {
    let (_dir, studio, data) = make_studio("format-direct-mixed");
    let mut pkg = fixture::build();
    let xml = pkg.get_str("word/document.xml").unwrap();
    let drawing = &xml[xml.find("<w:drawing>").unwrap()..xml.find("</w:drawing>").unwrap() + "</w:drawing>".len()];
    let mixed = |style: &str, text: &str| format!(r#"<w:p><w:pPr><w:pStyle w:val="{style}"/></w:pPr><w:r><w:t>{text}</w:t></w:r><w:r>{drawing}</w:r></w:p>"#);
    let paras = [mixed("a", "保留样式的图文段"), mixed("MyBody", "映射到正文的图文段"), mixed("MyBody", "自定义样式的图文段")].concat();
    insert_at_body_start(&mut pkg, &paras);
    let styles = pkg.get_str("word/styles.xml").unwrap().replacen("</w:styles>",
        r#"<w:style w:type="paragraph" w:customStyle="1" w:styleId="MyBody"><w:name w:val="My Body"/><w:basedOn w:val="a"/></w:style></w:styles>"#, 1);
    pkg.set("word/styles.xml", styles.into_bytes());
    let thesis = write_thesis(&studio.projects(), "论文.docx", pkg);
    let resolve = |raw: &str| Ok((PathBuf::from(raw), None));
    let ctx = direct_ctx(&studio, &data, &resolve);
    save_body_spec(&studio, &ctx, "正文");
    let (applied, result, _, _) = plan_apply(&ctx, &data, &studio, &thesis, "正文",
        json!({"paragraph_rules":[{"pattern":"^映射到正文", "style":"normal"}]}));
    assert_eq!(applied["fidelityProblems"], 0, "{}", fs::read_to_string(applied["reportPath"].as_str().unwrap()).unwrap());
    with_paragraphs(&result, |ps| {
        assert_eq!(w_attr(ps[0], &["pPr", "pStyle"], "val").as_deref(), Some("a"), "原稿写明的样式留着");
        assert_eq!(w_attr(ps[1], &["pPr", "pStyle"], "val"), None, "计划改成正文的照计划");
        assert_eq!(w_attr(ps[2], &["pPr", "pStyle"], "val").as_deref(), Some("MyBody"));
    });
}

/// 规范名以文件名为准：在 Finder 里改了名不算损坏；大小写不同也能取、改、删，重名不另存
#[test]
fn spec_name_follows_the_file_name() {
    let (_dir, studio, data) = make_studio("format-spec-filename");
    let spec = SavedSpec { name: "Thesis-ABC".into(), saved_at: String::new(), docs: vec![], requirements: sample_reqs(), problems: vec![], legacy_id: None };
    let path = store::save_spec(&studio, &spec, &crate::notes::NEVER).unwrap();
    // 站主在 Finder 里改了名
    let renamed = path.with_file_name("改过名.json");
    fs::rename(&path, &renamed).unwrap();
    let list = store::list_specs(&studio).unwrap();
    assert_eq!(list.len(), 1);
    assert!(!list[0].broken && list[0].name == "改过名", "{:?}", list[0]);
    let (loaded, _) = store::load_spec(&studio, "改过名").unwrap();
    assert_eq!(loaded.name, "改过名");
    assert!(matches!(store::load_spec(&studio, "Thesis-ABC"), Err(SpecLoadError::NotFound(_))));

    // 大小写不同
    let upper = renamed.with_file_name("Thesis-ABC.json");
    fs::rename(&renamed, &upper).unwrap();
    let (loaded, _) = store::load_spec(&studio, "thesis-abc").unwrap();
    assert_eq!(loaded.name, "Thesis-ABC");
    let mut dup = spec.clone();
    dup.name = "THESIS-abc".into();
    assert!(store::save_spec(&studio, &dup, &crate::notes::NEVER).unwrap_err().to_string().contains("已存在"));
    let id = spec.requirements[0].id.clone();
    let ctx = direct_ctx(&studio, &data, &|_| unreachable!());
    tools::spec(&json!({"action":"set","name":"THESIS-ABC","requirement":id,"enabled":false}), &ctx, InferredConfirm::List(vec![])).unwrap();
    let files: Vec<_> = fs::read_dir(upper.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".json")).collect();
    assert_eq!(files, ["Thesis-ABC.json"]);
    assert!(!store::load_spec(&studio, "Thesis-ABC").unwrap().0.requirements[0].enabled);
    let archived = store::delete_spec(&studio, "thesis-ABC", &crate::notes::NEVER).unwrap();
    assert!(archived.ends_with("Thesis-ABC.json"));
    assert!(matches!(store::load_spec(&studio, "Thesis-ABC"), Err(SpecLoadError::NotFound(_))));
}

#[test]
fn cancelled_format_writes_nothing() {
    let (_dir, studio, data) = make_studio("format-cancel");
    sample_spec(&studio, "规范");
    let thesis = write_thesis(&studio.projects(), "论文.docx", fixture::build_real_like());
    let stop = std::sync::atomic::AtomicBool::new(true);
    let resolve = |raw: &str| Ok((PathBuf::from(raw), None));
    let ctx = PathCtx { stop: &stop, ..direct_ctx(&studio, &data, &resolve) };
    let read = read_thesis(&thesis).unwrap();
    let plan = json!({"action":"save", "thesis":thesis, "spec":"规范", "sha256":read.sha256, "draft":{}});
    assert!(tools::plan(&plan, &ctx).is_err());
    assert!(!data.join("format/plans").exists());
    let set = json!({"action":"set", "name":"规范", "requirement":"A1", "enabled":false});
    assert!(tools::spec(&set, &ctx, InferredConfirm::List(vec![])).is_err());
    assert!(store::load_spec(&studio, "规范").unwrap().0.requirements[0].enabled);
    let create = json!({"action":"save", "name":"新规范", "docs":[write_sample_spec_doc(&studio)],
        "requirements":serde_json::from_str::<Value>(include_str!("../../fixtures/agent/requirements.mock.json")).unwrap()["requirements"]});
    assert!(tools::spec(&create, &ctx, InferredConfirm::List(vec![])).is_err());
    assert!(store::load_spec(&studio, "新规范").is_err());
    let delete = json!({"action":"delete","name":"规范"});
    assert!(tools::spec(&delete, &ctx, InferredConfirm::List(vec![])).is_err());
    assert!(store::load_spec(&studio, "规范").is_ok());
}

#[test]
fn cancelled_after_output_check_creates_no_copy() {
    let (_dir, studio, data) = make_studio("format-stop");
    sample_spec(&studio, "规范");
    let thesis = write_thesis(&studio.projects(), "论文.docx", fixture::build_real_like());
    let stop = std::sync::atomic::AtomicBool::new(false);
    let check = |_: &Path| {
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    };
    let ctx = PathCtx { stop: &stop, check_write: &check, ..direct_ctx(&studio, &data, &|_| unreachable!()) };
    assert!(tools::format_once(&ctx, &thesis, "规范", &[], None).is_err());
    assert_eq!(fs::read_dir(studio.projects()).unwrap().count(), 1);
}
