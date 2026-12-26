//! Word 选项卡「Format」菜单：列出 Studio 里的排版规范，照点的那一套把 Word 正开着的论文排出一份副本。
//! 不用模型：计划由程序出（`crate::format::auto`）。交给宏的话一律英文、只用 ASCII，详情在副本旁边的报告里。
//!
//! 副本由宏收到回话以后再请 Pith 打开（`open`）：宏还没跑完时 Word 不处理打开文件的事件。
//! 经启动服务打开，Word 的沙盒才不问授权。

use std::path::{Path, PathBuf};

use crate::Studio;
use crate::format::apply::{self, ApplyResult, Unsupported};
use crate::format::{extract, store};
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

/// 规范里有引擎还接不上的（目录、对称页边距）：说清楚是哪一条
fn refusal(studio: &Studio, spec: &str) -> Option<String> {
    let (saved, _) = store::load_spec(studio, spec).ok()?;
    let (what, ids) = apply::unsupported(&extract::assemble(&saved.name, &saved.requirements))?;
    let ids: Vec<String> = ids.into_iter().filter(|id| id.is_ascii()).collect();
    let rule = if ids.is_empty() { "one rule".to_string() } else { format!("rule {}", ids.join(", ")) };
    let (asks, by_hand) = match what {
        Unsupported::Toc => ("a generated table of contents", "add the table of contents in Word"),
        Unsupported::MirrorMargins => ("mirrored margins for two-sided printing", "set mirrored margins in Word"),
    };
    Some(format!("This format asks for {asks} ({rule}), which Pith cannot do yet. Nothing was changed.\n\nAsk Pith in a chat to turn that rule off, format again, then {by_hand}."))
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
    let path = local_document(studio, data_dir, home, full_name)?;
    if tools::stored_original(studio, data_dir, &path) {
        return Err(Unusable::OffLimits);
    }
    Ok(path)
}

fn local_document(studio: &Path, data_dir: &Path, home: &Path, full_name: &str) -> Result<PathBuf, Unusable> {
    let path = document_path(full_name).ok_or(Unusable::NotOnDisk)?.canonicalize().map_err(Unusable::Io)?;
    if !path.starts_with(roots::real(studio)) && (path.starts_with(roots::real(data_dir)) || roots::off_limits(home).iter().any(|(_, dir)| roots::inside(dir, &path))) {
        return Err(Unusable::OffLimits);
    }
    Ok(path)
}

/// 排一份，交回（英文小结、新副本、是否要人核对）
pub fn run(studio: &Studio, data_dir: &Path, home: &Path, spec: &str, full_name: &str) -> Result<(String, PathBuf, bool), String> {
    let path = local_document(&studio.root, data_dir, home, full_name).map_err(|e| if matches!(e, Unusable::OffLimits) { ELSEWHERE } else { MISSING })?;
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx")) {
        return Err("Pith formats .docx files only. Save this document as .docx first.".into());
    }
    let studio = Studio { root: roots::real(&studio.root), ..studio.clone() };
    if let Some(e) = refusal(&studio, spec) {
        return Err(e);
    }
    let resolve = |_: &str| Err(ToolErr::Invalid("Word 里只排正开着的那份。".into()));
    let ctx = PathCtx { stop: &crate::notes::NEVER, studio: &studio, data_dir, resolve: &resolve, studio_only: false, check_write: &|_| Ok(()), in_project: &|_| true };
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
    let review = !draft.unsure.is_empty() || result.spec_failed + result.spec_unchecked > 0;
    Ok((summary(&result, draft.unsure.len(), beside), out, review))
}

fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

fn summary(r: &ApplyResult, unsure: usize, beside: bool) -> String {
    let mut s = format!("Formatted {}.", count(r.styled, "paragraph"));
    if unsure > 0 {
        s.push_str(&format!(" Pith was not sure about {unsure} more and left {} alone.", if unsure == 1 { "it" } else { "them" }));
    }
    s.push_str(&format!(" {} passed.", count(r.spec_checks - r.spec_failed - r.spec_unchecked, "check")));
    if r.spec_failed > 0 {
        s.push_str(&format!(" {} did not pass.", count(r.spec_failed, "check")));
    }
    if r.spec_unchecked > 0 {
        s.push_str(&format!(" {} left unchecked.", count(r.spec_unchecked, "check")));
    }
    let place = if beside { "next to this document" } else { "in Projects/Formatted in your Studio" };
    s.push_str(&format!("\n\nThe new copy and its report are {place}. This document was not changed."));
    s
}

pub(super) const OPEN_ERROR: &str = "Cannot open the copy. Find it in Finder.";

pub(super) struct CopyFile {
    path: PathBuf,
    dev: u64,
    ino: u64,
    size: u64,
    modified: std::time::SystemTime,
    issued: std::time::Instant,
}

impl CopyFile {
    pub(super) fn new(path: PathBuf) -> Result<Self, String> {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::symlink_metadata(&path).map_err(|_| OPEN_ERROR)?;
        if !meta.is_file() {
            return Err(OPEN_ERROR.into());
        }
        Ok(Self {
            path, dev: meta.dev(), ino: meta.ino(), size: meta.len(),
            modified: meta.modified().map_err(|_| OPEN_ERROR)?,
            issued: std::time::Instant::now(),
        })
    }

    pub(super) fn checked_path(&self) -> Result<&Path, String> {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::symlink_metadata(&self.path).map_err(|_| OPEN_ERROR)?;
        if self.issued.elapsed() >= std::time::Duration::from_secs(300)
            || !meta.is_file()
            || (meta.dev(), meta.ino(), meta.len()) != (self.dev, self.ino, self.size)
            || meta.modified().ok() != Some(self.modified)
        {
            return Err(OPEN_ERROR.into());
        }
        Ok(&self.path)
    }
}

/// 在 Word 里打开副本。不等 Word 应答
pub(super) fn open(copy: &CopyFile) -> Result<(), String> {
    let copy = copy.checked_path()?;
    let mut child = std::process::Command::new("/usr/bin/open").args(["-b", "com.microsoft.Word"]).arg(copy).spawn().map_err(|e| {
        eprintln!("打不开排好的副本：{e}");
        OPEN_ERROR.to_string()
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
    fn copy_rejects_in_place_edits() {
        let dir = crate::db::tests::temp_dir("word-in-place");
        let path = dir.join("copy.docx");
        std::fs::write(&path, "a").unwrap();
        let copy = CopyFile::new(path.clone()).unwrap();
        assert_eq!(copy.checked_path().unwrap(), path);
        let mut expired = CopyFile::new(path.clone()).unwrap();
        expired.issued -= std::time::Duration::from_secs(301);
        assert!(expired.checked_path().is_err());
        let mut stale = CopyFile::new(path.clone()).unwrap();
        stale.modified = std::time::SystemTime::UNIX_EPOCH;
        assert!(stale.checked_path().is_err());
        std::fs::write(path, "edited").unwrap();
        assert!(copy.checked_path().is_err());
    }

    #[test]
    fn word_summary_includes_failed_and_unchecked_rules() {
        let (dir, studio, data) = make_studio("word-format-checks");
        sample_spec(&studio, "示例规范");
        let thesis = studio.projects().join("论文.docx");
        std::fs::write(&thesis, engine_word::samples::build_real_like().write().unwrap()).unwrap();
        let (text, _, review) = run(&studio, &data, &dir, "示例规范", &thesis.display().to_string()).unwrap();
        assert!(review && text.contains("did not pass") && text.contains("unchecked"), "{text}");
    }

    #[test]
    fn final_copy_refuses_stored_originals() {
        let (dir, studio, data) = make_studio("word-format-boundary");
        let path = studio.sources().join("论文.docx");
        std::fs::write(&path, []).unwrap();
        assert!(matches!(document(&studio.root, &data, &dir, &path.display().to_string()), Err(Unusable::OffLimits)));
    }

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
        let (text, out, _) = run(&studio, &data, &dir.join("home"), "示例规范", &thesis.display().to_string()).unwrap();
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

    /// 目录、对称页边距还没接上：菜单里点了要说清是哪一条
    #[test]
    fn unsupported_rules_are_named() {
        use crate::format::tests::{sample_reqs, save_reqs};
        let (dir, studio, data) = make_studio("word-format-unsupported");
        let thesis = dir.join("a.docx");
        std::fs::write(&thesis, engine_word::samples::build().write().unwrap()).unwrap();
        for (name, target, prop, value, words) in [("目录规范", "toc_build", "depth", "2", "table of contents"), ("双面规范", "page", "mirror_margins", "true", "mirrored margins")] {
            let mut reqs = sample_reqs();
            let r = reqs.iter_mut().find(|r| r.enabled && !r.settings.is_empty()).unwrap();
            r.settings.push(extract::Setting { target: target.into(), prop: prop.into(), value: value.into(), error: None });
            let id = r.id.clone();
            save_reqs(&studio, name, reqs);
            let e = run(&studio, &data, &dir.join("home"), name, &thesis.display().to_string()).unwrap_err();
            assert!(e.is_ascii() && e.contains(words) && e.contains(&format!("(rule {id})")), "{e}");
        }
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
