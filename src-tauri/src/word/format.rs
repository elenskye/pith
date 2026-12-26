//! Word 选项卡「Format」菜单：列出 Studio 里的排版规范，照点的那一套把 Word 正开着的论文排出一份副本。
//! 不用模型：计划由程序出（`crate::format::auto`）。交给宏的话一律英文、只用 ASCII，详情在副本旁边的报告里。
//!
//! 副本由宏收到回话、弹过小结以后再请 Pith 打开（`open`）：宏还没跑完时 Word 不处理打开文件的事件。
//! 经启动服务打开，Word 的沙盒才不问授权。

use std::path::{Path, PathBuf};

use crate::Studio;
use crate::format::apply::ApplyResult;
use crate::format::store;
use crate::format::tools::{self, PathCtx, ToolErr};
use crate::project::roots;

const ELSEWHERE: &str = "This document is kept in a folder Pith does not write to. Save a copy somewhere else, then format that copy.";
const MISSING: &str = "Pith could not find this document on this Mac. If it is only in the cloud, save a copy on this Mac first.";

/// 能用的规范名：读得出来、有启用的自动设置
pub fn names(studio: &Studio) -> Result<Vec<String>, String> {
    Ok(store::list_specs(studio)?.into_iter().filter(|s| !s.broken && s.auto_enabled > 0).map(|s| s.name).collect())
}

/// Word 报的 `FullName`：一般是 POSIX 路径；老写法是「Macintosh HD:Users:…」（里面的 `/` 是文件名里的冒号）；云端的是网址
fn document_path(full_name: &str) -> Option<PathBuf> {
    let s = full_name.trim();
    if s.starts_with('/') {
        return Some(PathBuf::from(s));
    }
    if s.contains("://") {
        return None;
    }
    let (disk, rest) = s.split_once(':')?;
    let swapped: String = rest.chars().map(|c| match c {
        ':' => '/',
        '/' => ':',
        c => c,
    }).collect();
    let other = Path::new("/Volumes").join(disk).join(&swapped);
    Some(if other.exists() { other } else { Path::new("/").join(swapped) })
}

/// 文稿用不了的原因；怎么说由各个命令定
#[derive(Debug)]
pub enum Unusable {
    /// 没存过盘，或在云端
    NotOnDisk,
    Io(std::io::Error),
    /// Zotero、Pith 的数据目录里
    OffLimits,
}

/// Word 里开着的那份在本机的真身。照对话里挂文件夹的规矩：Zotero、Pith 的数据目录不碰（Studio 可以在数据目录里）
pub fn document(studio: &Path, data_dir: &Path, home: &Path, full_name: &str) -> Result<PathBuf, Unusable> {
    let path = document_path(full_name).ok_or(Unusable::NotOnDisk)?.canonicalize().map_err(Unusable::Io)?;
    if !path.starts_with(roots::real(studio)) && (path.starts_with(roots::real(data_dir)) || roots::off_limits(home).iter().any(|(_, dir)| roots::inside(dir, &path))) {
        return Err(Unusable::OffLimits);
    }
    Ok(path)
}

/// 排一份，交回（英文小结，新副本）
pub fn run(studio: &Studio, data_dir: &Path, home: &Path, spec: &str, full_name: &str) -> Result<(String, PathBuf), String> {
    let path = document(&studio.root, data_dir, home, full_name).map_err(|e| if matches!(e, Unusable::OffLimits) { ELSEWHERE } else { MISSING })?;
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx")) {
        return Err("Pith formats .docx files only. Save this document as .docx first.".into());
    }
    let studio = Studio { root: roots::real(&studio.root), ..studio.clone() };
    let resolve = |_: &str| Err(ToolErr::Invalid("Word 里只排正开着的那份。".into()));
    let ctx = PathCtx { studio: &studio, data_dir, resolve: &resolve, studio_only: false, check_write: &|_| Ok(()), in_project: &|_| true };
    let (result, draft) = tools::format_once(&ctx, &path, spec, &[], None).map_err(|e| {
        eprintln!("从 Word 排版没有成：{e}");
        match e {
            ToolErr::NotFound(_) => "This format is no longer in Pith. Open the Format menu again.",
            _ => "Pith could not format this document, and nothing was changed. Ask Pith in a chat to format it with the same rules to see the reason.",
        }.to_string()
    })?;
    let out = result.output_path.as_ref().filter(|_| result.delivered).map(PathBuf::from)
        .ok_or_else(|| format!("Pith checked its own result and found {}, so it wrote no copy. Your document was not changed.", count(result.fidelity_problems, "problem")))?;
    let beside = out.parent() == path.parent();
    Ok((summary(&result, draft.unsure.len(), beside), out))
}

fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

fn summary(r: &ApplyResult, unsure: usize, beside: bool) -> String {
    let mut s = format!("Formatted {}.", count(r.styled, "paragraph"));
    if unsure > 0 {
        s.push_str(&format!(" Pith was not sure about {unsure} more and left {} alone.", if unsure == 1 { "it" } else { "them" }));
    }
    if r.spec_failed > 0 {
        s.push_str(&format!(" {} did not pass.", count(r.spec_failed, "check")));
    }
    let place = if beside { "next to this document" } else { "in Projects/Formatted in your Studio" };
    s.push_str(&format!("\n\nThe new copy and its report are {place}. This document was not changed."));
    s
}

/// 在 Word 里打开副本。不等 Word 应答
pub fn open(copy: &Path) -> Result<(), String> {
    let mut child = std::process::Command::new("/usr/bin/open").args(["-b", "com.microsoft.Word"]).arg(copy).spawn().map_err(|e| {
        eprintln!("打不开排好的副本：{e}");
        "Pith could not open the new copy in Word. Open it in Finder.".to_string()
    })?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::tests::{make_studio, sample_spec};
    use engine_word::package::Package;
    use pith_word::cite::fixture::{self, NumberedRender};

    #[test]
    fn word_paths_in_every_form() {
        assert_eq!(document_path("/Users/x/论文.docx"), Some("/Users/x/论文.docx".into()));
        assert_eq!(document_path("Macintosh HD:Users:x:a/b.docx"), Some("/Users/x/a:b.docx".into()));
        assert_eq!(document_path("https://d.docs.live.net/abc/a.docx"), None);
        assert_eq!(document_path("Document1"), None);
    }

    fn refresh(bytes: &[u8]) -> pith_word::cite::docx::Refreshed {
        let lib = |uids: &std::collections::BTreeSet<String>| fixture::lookup(uids);
        let mut n = 0;
        pith_word::cite::docx::refresh(bytes, None, &lib, &NumberedRender, &mut || { n += 1; format!("n{n}") }, fixture::NOW).unwrap()
    }

    /// 合成论文里放进引文控件、书目和数据部件，刷新过一次
    fn cited_thesis() -> Vec<u8> {
        let seed = Package::read(&fixture::seed("gbt7714-2015-numeric", false)).unwrap();
        let body = seed.get_str("word/document.xml").unwrap();
        let body = &body[body.find("<w:body>").unwrap() + 8..body.rfind("<w:sectPr>").unwrap()];
        let mut pkg = engine_word::samples::build_thesis_like();
        let mut put = |part: &str, before: &str, add: &str| {
            let xml = pkg.get_str(part).unwrap();
            let at = xml.rfind(before).unwrap();
            pkg.set(part, format!("{}{add}{}", &xml[..at], &xml[at..]).into_bytes());
        };
        put("word/document.xml", "<w:sectPr", body);
        put("word/_rels/document.xml.rels", "</Relationships>", r#"<Relationship Id="rIdPithData" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml" Target="../customXml/item1.xml"/>"#);
        put("[Content_Types].xml", "</Types>", r#"<Override PartName="/customXml/itemProps1.xml" ContentType="application/vnd.openxmlformats-officedocument.customXmlProperties+xml"/>"#);
        for part in ["customXml/item1.xml", "customXml/itemProps1.xml", "customXml/_rels/item1.xml.rels"] {
            pkg.set(part, seed.get(part).unwrap().to_vec());
        }
        refresh(&pkg.write().unwrap()).bytes
    }

    /// 带 Pith 引文的论文：排完引文控件和数据部件都在，新副本还能刷新
    #[test]
    fn a_cited_thesis_is_formatted_and_can_still_be_refreshed() {
        let (dir, studio, data) = make_studio("word-format");
        sample_spec(&studio, "示例规范");
        assert_eq!(names(&studio).unwrap(), ["示例规范"]);
        let thesis = dir.join("论文.docx");
        let before = cited_thesis();
        std::fs::write(&thesis, &before).unwrap();
        let (text, out) = run(&studio, &data, &dir.join("home"), "示例规范", &thesis.display().to_string()).unwrap();
        assert!(text.is_ascii() && text.starts_with("Formatted ") && text.contains("next to this document"), "{text}");
        assert_eq!(std::fs::read(&thesis).unwrap(), before, "原稿不动");
        let bytes = std::fs::read(&out).unwrap();
        let count = |b: &[u8]| Package::read(b).unwrap().get_str("word/document.xml").unwrap().matches("pith:cite:").count();
        assert!(count(&before) > 0);
        assert_eq!(count(&bytes), count(&before), "引文控件都在");
        let r = refresh(&bytes);
        assert_eq!(r.plan.citations.len(), fixture::SEED_CITATIONS.len());
        assert!(r.plan.issues.is_empty(), "{:?}", r.plan.issues);
        assert!(!r.plan.store.items.is_empty(), "数据部件还在");
        assert!(r.plan.citations.iter().all(|c| !c.changed), "引文的字没有被排版改动");
    }

    #[test]
    fn refusals_are_in_plain_english() {
        let (dir, studio, data) = make_studio("word-format-refuse");
        let home = dir.join("home");
        let run = |spec: &str, p: &Path| run(&studio, &data, &home, spec, &p.display().to_string()).unwrap_err();
        assert!(run("x", &dir.join("没有.docx")).contains("could not find"));
        let doc = dir.join("a.doc");
        std::fs::write(&doc, b"x").unwrap();
        assert!(run("x", &doc).contains(".docx files only"));
        let thesis = |d: PathBuf| {
            std::fs::create_dir_all(&d).unwrap();
            let p = d.join("a.docx");
            std::fs::write(&p, engine_word::samples::build().write().unwrap()).unwrap();
            p
        };
        assert_eq!(run("x", &thesis(home.join("Zotero/storage"))), ELSEWHERE);
        assert_eq!(run("x", &thesis(home.join("Pith"))), ELSEWHERE);
        assert_eq!(run("x", &thesis(data.join("files"))), ELSEWHERE);
        assert!(run("没有这套", &thesis(dir.join("ok"))).contains("no longer in Pith"));
        assert!(names(&studio).unwrap().is_empty());
    }
}
