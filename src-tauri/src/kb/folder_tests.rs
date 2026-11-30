//! 1.3.0 第 5 期：文件夹进知识库、本机 PDF、扫描页亮段、导入文献库（`decisions/0044`）

use std::path::Path;
use std::sync::atomic::AtomicBool;

use engine_pdf::samples::Sample;
use serde_json::json;

use super::{files, folders, passages, pdf as kbpdf, store, to_library};
use crate::AppState;
use crate::db::tests::temp_dir;
use crate::paths::DataPaths;
use crate::pdf::{index, store as pdfstore};

const NOW: &str = "2026-11-30T12:00:00Z";

fn app(name: &str) -> (crate::db::tests::TempDir, AppState, String) {
    let dir = temp_dir(name);
    let state = AppState::init(DataPaths::new(dir.join("data")));
    let kb = state.with_db(|c| store::kb_create(c, "文件夹", "", NOW)).unwrap();
    (dir, state, kb)
}

fn read_pdfs(state: &AppState) {
    let ix = index::Indexer::default();
    while let Some(todo) = state.with_db(|c| pdfstore::next(c)).unwrap() {
        assert!(index::read_one(state, &state.paths, &ix, &todo).unwrap());
        state.with_db(|c| kbpdf::on_pdf_ready(c, &todo.sha256)).unwrap();
    }
}

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// 一个混着几种文件的文件夹
fn folder(dir: &Path) -> std::path::PathBuf {
    let f = dir.join("读书");
    write(&f.join("分工.md"), "# 分工\n\n第一段，讲熟练。\n\n## 市场\n\n第二段，讲市场的范围。\n");
    write(&f.join("笔记.txt"), "第一行笔记。\n\n第二段笔记。\n");
    write(&f.join("课/第一讲.srt"), "1\n00:00:01,000 --> 00:00:03,000\n大家好。\n\n2\n00:00:04,000 --> 00:00:06,000\n今天讲分工。\n");
    write(&f.join(".obsidian/app.md"), "隐藏的");
    write(&f.join("node_modules/x/readme.md"), "依赖");
    write(&f.join("表.xlsx"), "不是表");
    write(&f.join("空.txt"), "");
    std::fs::write(f.join("论文.pdf"), Sample::TextEn.generate().unwrap()).unwrap();
    f.canonicalize().unwrap()
}

fn plant(state: &AppState, folder: &Path, kb: &str) -> folders::Done {
    let scan = state.with_db(|c| folders::scan(c, folder)).unwrap();
    let paths: Vec<String> = scan.todo.iter().map(|e| e.path.clone()).collect();
    folders::plant_all(state, &scan.folder, kb, &paths, &AtomicBool::new(false), &mut |_, _, _| {}).unwrap()
}

#[test]
fn a_folder_is_listed_first_with_what_gets_skipped_and_why() {
    let (dir, state, _kb) = app("kb-folder-scan");
    let f = folder(&dir);
    let scan = state.with_db(|c| folders::scan(c, &f)).unwrap();
    let rels: Vec<&str> = scan.todo.iter().map(|e| e.rel.as_str()).collect();
    assert_eq!(rels, ["分工.md", "笔记.txt", "论文.pdf", "课/第一讲.srt"]);
    assert!(scan.todo.iter().all(|e| e.status == "new"));
    assert!(!scan.known && scan.same == 0 && scan.missing.is_empty());
    let why = |rel: &str| scan.skipped.iter().find(|s| s.rel == rel).map(|s| s.why.clone()).unwrap_or_else(|| panic!("没跳过 {rel}：{:?}", scan.skipped));
    assert_eq!(why(".obsidian"), "隐藏文件夹");
    assert!(why("node_modules").contains("依赖"));
    assert!(why("表.xlsx").contains("不认得的格式（.xlsx）"));
    assert_eq!(why("空.txt"), "空文件");
    let kinds: Vec<(String, usize)> = scan.kinds.iter().map(|k| (k.label.clone(), k.count)).collect();
    assert!(kinds.contains(&("PDF".into(), 1)) && kinds.contains(&("字幕".into(), 1)) && kinds.contains(&("Markdown".into(), 1)));
}

#[test]
fn replanting_a_folder_reads_only_what_changed_and_marks_what_is_gone() {
    let (dir, state, kb) = app("kb-folder-again");
    let f = folder(&dir);
    let first = plant(&state, &f, &kb);
    assert!(!first.stopped && first.left == 0 && first.missing == 0);
    assert!(first.planted.iter().all(|p| p.status == "new"), "{:?}", first.planted);
    assert_eq!(state.with_db(|c| folders::list(c)).unwrap()[0].files, 4);
    // 再扫一遍：都没改
    let again = state.with_db(|c| folders::scan(c, &f)).unwrap();
    assert!(again.known && again.todo.is_empty() && again.same == 4, "{again:?}");
    // 改一份、删一份、加一份
    let md = f.join("分工.md");
    let m = state.with_db(|c| store::materials(c, Some(&kb))).unwrap().into_iter().find(|m| m.title == "分工").unwrap();
    let before = state.with_db(|c| passages::all(c, m.id)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    write(&md, "# 分工\n\n第一段，讲熟练。\n\n## 市场\n\n第二段，讲市场的范围。\n\n## 新的一节\n\n第三段，加的。\n");
    std::fs::remove_file(f.join("笔记.txt")).unwrap();
    write(&f.join("新的.md"), "新加的一份。\n");
    let scan = state.with_db(|c| folders::scan(c, &f)).unwrap();
    let todo: Vec<(&str, &str)> = scan.todo.iter().map(|e| (e.rel.as_str(), e.status.as_str())).collect();
    assert_eq!(todo, [("分工.md", "changed"), ("新的.md", "new")]);
    assert_eq!(scan.missing.len(), 1);
    assert_eq!((scan.missing[0].rel.as_str(), scan.missing[0].title.as_str()), ("笔记.txt", "笔记"));
    let done = plant(&state, &f, &kb);
    assert_eq!(done.missing, 1);
    let st: Vec<&str> = done.planted.iter().map(|p| p.status.as_str()).collect();
    assert_eq!(st, ["updated", "new"]);
    // 改过的那份：没改的块 id 不变
    let after = state.with_db(|c| passages::all(c, m.id)).unwrap();
    assert!(after.len() > before.len());
    for b in &before {
        assert!(after.iter().any(|a| a.id == b.id && a.text == b.text), "块 {} 换了 id", b.id);
    }
    // 原文件没了的：材料留着、标出来；文件回来了再种一次清掉
    let gone = state.with_db(|c| store::materials(c, Some(&kb))).unwrap().into_iter().find(|m| m.title == "笔记").unwrap();
    assert!(gone.missing.is_some());
    write(&f.join("笔记.txt"), "第一行笔记。\n\n第二段笔记。\n");
    plant(&state, &f, &kb);
    let back = state.with_db(|c| store::material_get(c, &gone.uid)).unwrap();
    assert!(back.missing.is_none());
    assert_eq!(state.with_db(|c| folders::list(c)).unwrap()[0].missing, 0);
}

#[test]
fn a_folder_can_be_stopped_and_the_same_content_twice_is_one_material() {
    let (dir, state, kb) = app("kb-folder-stop");
    let f = folder(&dir);
    std::fs::copy(f.join("笔记.txt"), f.join("笔记副本.txt")).unwrap();
    let scan = state.with_db(|c| folders::scan(c, &f)).unwrap();
    let paths: Vec<String> = scan.todo.iter().map(|e| e.path.clone()).collect();
    let stop = AtomicBool::new(false);
    let first = folders::plant_all(&state, &scan.folder, &kb, &paths, &stop, &mut |n, _, _| {
        if n == 2 {
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    })
    .unwrap();
    assert!(first.stopped && first.planted.len() == 3 && first.left == paths.len() - 3);
    let done = plant(&state, &f, &kb);
    assert!(!done.stopped);
    // 同样内容的两份：一份材料，另一条路径记着（再扫是「没改」）
    let copies: Vec<&files::Planted> = first.planted.iter().chain(done.planted.iter()).filter(|p| p.name.starts_with("笔记")).collect();
    assert!(copies.iter().any(|p| p.status == "same"), "{copies:?}");
    assert_eq!(state.with_db(|c| store::materials(c, Some(&kb))).unwrap().iter().filter(|m| m.title.starts_with("笔记")).count(), 1);
    let again = state.with_db(|c| folders::scan(c, &f)).unwrap();
    assert!(again.todo.is_empty(), "{:?}", again.todo);
}

#[test]
fn a_local_pdf_is_read_in_the_background_cut_by_page_and_readable_by_the_model() {
    let (dir, state, kb) = app("kb-local-pdf");
    let path = dir.join("论文.pdf");
    std::fs::write(&path, Sample::TextEn.generate().unwrap()).unwrap();
    let p = folders::plant_one(&state, &kb, &path.to_string_lossy());
    assert_eq!(p.status, "new", "{:?}", p.error);
    let m = p.material.unwrap();
    assert_eq!((m.kind.as_str(), m.passages, m.to_library.as_deref()), ("full", 0, Some("pdf")));
    // 本机 PDF 先读
    let todo = state.with_db(|c| pdfstore::next(c)).unwrap().unwrap();
    assert!(todo.attachment_id.is_none() && todo.file.is_some());
    read_pdfs(&state);
    let m = state.with_db(|c| store::material_get(c, &m.uid)).unwrap();
    assert!(m.passages > 0);
    let ps = state.with_db(|c| passages::all(c, m.id)).unwrap();
    assert!(ps.iter().all(|x| x.attachment.is_none() && x.pdf_page.is_some()));
    // 给模型的编号是 FILE-n、pdf_read 认得；页边注带文件号（阅读器只看）
    let src = state.with_db(|c| super::retrieve::source(c, m.id)).unwrap();
    let file = src.pdf_file.unwrap();
    assert!(super::retrieve::pdf_at_of(&ps[0], &src).contains(&format!("FILE-{file} 物理第")));
    assert_eq!(crate::pdf::tools::parse_file_id(&format!("FILE-{file}")), Some(-file));
    let opened = state.with_db(|c| crate::pdf::tools::library_pdf(c, &state.paths, -file)).unwrap();
    assert!(opened.is_file());
    let cites = state.with_db(|c| super::cite::cites(c, &[super::cite::Handle::P(ps[0].id)])).unwrap();
    assert_eq!((cites[0].file, cites[0].attachment), (Some(file), None));
    // 引用点开：在那一页上找得到框
    let (pdf, _) = state.with_db(|c| kbpdf::passage_pdf(c, &state.paths, &ps[0])).unwrap();
    let doc = engine_pdf::Document::open(&pdf).unwrap();
    let page = ps.iter().find(|x| x.pdf_page == Some(2)).unwrap();
    assert!(!kbpdf::passage_marks(&doc, 0, 2, &page.text).rects.is_empty());
    // 再种同一个文件：同一份
    let again = folders::plant_one(&state, &kb, &path.to_string_lossy());
    assert_eq!(again.status, "same");
}

#[test]
fn a_pdf_already_in_the_library_is_planted_as_that_attachment() {
    let (dir, state, kb) = app("kb-local-pdf-library");
    let path = dir.join("Valleys.pdf");
    std::fs::write(&path, Sample::TextEn.generate().unwrap()).unwrap();
    let att = state
        .with_db(|c| {
            let item = crate::edit::item_create(c, "journalArticle", None)?;
            crate::edit::attachment_add(c, &state.paths.attachments, Some(item), &path).map(|(a, _)| a)
        })
        .unwrap();
    let copy = dir.join("别处/副本.pdf");
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::copy(&path, &copy).unwrap();
    let p = folders::plant_one(&state, &kb, &copy.to_string_lossy());
    assert_eq!(p.status, "library");
    let m = p.material.unwrap();
    assert_eq!((m.source_kind.as_deref(), m.source_ref.clone()), (Some("attachment"), Some(att.to_string())));
    assert!(m.to_library.is_none() && m.item.is_some());
    // 再扫这个文件夹：认得是种过的
    let scan = state.with_db(|c| folders::scan(c, &copy.parent().unwrap().canonicalize().unwrap())).unwrap();
    assert_eq!((scan.todo.len(), scan.same), (0, 1), "{scan:?}");
}

#[test]
fn scanned_pages_light_up_line_by_line_with_the_lines_saved_while_reading() {
    let (dir, state, kb) = app("kb-scan-marks");
    let path = dir.join("扫描.pdf");
    std::fs::write(&path, Sample::ScannedTwoColumn.generate().unwrap()).unwrap();
    let m = folders::plant_one(&state, &kb, &path.to_string_lossy()).material.unwrap();
    read_pdfs(&state);
    let m = state.with_db(|c| store::material_get(c, &m.uid)).unwrap();
    assert_eq!(m.kind, "scan");
    let ps = state.with_db(|c| passages::all(c, m.id)).unwrap();
    let p = ps.iter().find(|x| x.role == "body" && x.text.chars().count() > 40).unwrap();
    let (pdf, sha) = state.with_db(|c| kbpdf::passage_pdf(c, &state.paths, p)).unwrap();
    let page = p.pdf_page.unwrap() as u32;
    let saved = state.with_db(|c| pdfstore::lines(c, &sha, page)).unwrap().expect("后台读的时候存下了识别的行");
    assert!(!saved.is_empty());
    let doc = engine_pdf::Document::open(&pdf).unwrap();
    let mut asked = 0;
    let marks = kbpdf::passage_marks_with(&doc, 0, page as i64, &p.text, &mut || {
        asked += 1;
        saved.clone()
    });
    assert_eq!(asked, 1);
    assert!(!marks.rects.is_empty(), "扫描页上这一段要亮");
    // 别的段的行不亮：亮的框都是这一段的字
    let other = ps.iter().find(|x| x.pdf_page == p.pdf_page && x.id != p.id && x.text.chars().count() > 40);
    if let Some(o) = other {
        let theirs = kbpdf::passage_marks_with(&doc, 0, page as i64, &o.text, &mut || saved.clone());
        assert!(theirs.rects.iter().all(|r| !marks.rects.contains(r)), "两段亮的行不重叠");
    }
}

#[test]
fn ocr_lines_match_a_passage_even_when_columns_are_interleaved() {
    let text = "27\n\n社会资本、政治效能感与公众参与社会矛盾治理意愿\n\n对社会和谐发展的危害，提高公 通过活动交流等方式来提高 意愿。";
    let lines = ["27", "社会资本、政治效能感与公众参与社会矛盾治理意愿", "对社会和谐发展的危害，提高公", "通过活动交流等方式来提高", "意愿。", "别的段落里的一行字", "2021"];
    let hits = kbpdf::ocr_hits(&lines, text);
    assert_eq!(hits, [0, 1, 2, 3, 4], "短行挨着算上的才算；别的段、页码不算");
    // 块从一行中间开始：认开头那一行
    assert_eq!(kbpdf::ocr_hits(&["前一段的结尾。这一块的开头八个字", "接着的第二行文字"], "这一块的开头八个字接着的第二行文字"), [0, 1]);
    // 块把页脚并了进来（「…的实际美國去工業化的迷思」）：页首同样字的标题不单独亮，挨着正文的页脚亮
    let scan = ["美國去工業化的迷思", "Favorite", "Status Final", "主流觀點普遍認為，美國製造業日漸萎縮", "但如果因此斷定美國的工業領導地位衰落，則忽略了", "一個關鍵事實：這裡使用的工業附加價值數據", "美國去工業化的迷思", "1"];
    let block = "但如果因此斷定美國的工業領導地位衰落，則忽略了一個關鍵事實：這裡使用的工業附加價值數據美國去工業化的迷思";
    assert_eq!(kbpdf::ocr_hits(&scan, block), [4, 5, 6]);
    assert_eq!(kbpdf::ocr_hits(&["美國去工業化的迷思", "Favorite"], "美國去工業化的迷思"), [0], "整块很短的照旧");
    assert_eq!(kbpdf::squash_line("inter-"), "inter");
    assert_eq!(kbpdf::squash_line("2-"), "2-");
}

#[test]
fn dois_and_pdf_titles_are_recognized() {
    assert_eq!(to_library::find_doi("DOI: 10.1016/j.jpubeco.2021.104512.").as_deref(), Some("10.1016/j.jpubeco.2021.104512"));
    assert_eq!(to_library::find_doi("(https://doi.org/10.1093/qje/qjab012)").as_deref(), Some("10.1093/qje/qjab012"));
    assert_eq!(to_library::find_doi("编号 10.12345/abc（2021）").as_deref(), Some("10.12345/abc"));
    assert!(to_library::find_doi("版本 10.2 发布").is_none());
    assert!(files::pdf_title_usable("Social Capital and Political Efficacy"));
    assert!(files::pdf_title_usable("World Development Report 2020: Trading for Development"));
    for bad in ["Microsoft Word - 论文终稿.docx", "untitled", "paper.pdf", "abc", "S0008423915001080jra 791..813", "doi:10.1017/S0008423915001080"] {
        assert!(!files::pdf_title_usable(bad), "{bad}");
    }
}

#[test]
fn a_local_pdf_goes_into_the_library_with_what_the_model_read_and_keeps_its_passages() {
    use crate::gateway::mock::{MockModel, Turn};
    let (dir, state, kb) = app("kb-to-library");
    let path = dir.join("社会资本.pdf");
    std::fs::write(&path, Sample::TextEn.generate().unwrap()).unwrap();
    let m = folders::plant_one(&state, &kb, &path.to_string_lossy()).material.unwrap();
    read_pdfs(&state);
    let before = state.with_db(|c| passages::all(c, store::material_id(c, &m.uid)?)).unwrap();
    let plan = state.with_db(|c| to_library::plan(c, &state.paths.root, &m.uid)).unwrap();
    let to_library::Plan::Pdf { material, file, path: stored, .. } = plan else { panic!("是本机 PDF") };
    let text = state.with_db(|c| to_library::first_pages(c, &file.sha256)).unwrap().expect("后台读过了");
    assert!(to_library::find_doi(&text).is_none());
    // 模型读第一页（脚本）
    let spec = crate::gateway::catalog::main_of(crate::gateway::Provider::Deepseek);
    let model = MockModel::scripted(
        spec,
        vec![Turn::text(r#"好的：{"itemType": "journalArticle", "title": "A Quiet Valley", "creators": [{"lastName": "Doe", "firstName": "Jane"}, {"lastName": "张", "firstName": "三"}], "date": "2021", "publicationTitle": "Journal of Valleys", "volume": "3", "pages": "1-9", "university": "", "language": "en"}"#)],
    );
    let meter = crate::gateway::meter::Meter::new(&state.paths.root, 5.0, Default::default());
    let (meta, _) = to_library::ask_model(&model, &meter, &file.name, &text, &AtomicBool::new(false)).unwrap();
    let meta = meta.expect("认出了题名");
    assert!(model.requests()[0].messages[0].text().contains("第一页"));
    assert_eq!(meta.fields.get("container").map(String::as_str), Some("Journal of Valleys"));
    assert!(!meta.fields.contains_key("university"), "空的不要");
    let item = state
        .with_db(|c| {
            let tx = crate::common::Tx::begin(c)?;
            let (item, mut refs) = to_library::create_item(c, &meta, None, &m.uid, "model")?;
            let (att, more) = to_library::add_pdf(c, &state.paths.attachments, item, &stored, &file.name)?;
            refs.extend(more);
            to_library::switch_to_attachment(c, material, file.id, att)?;
            tx.commit()?;
            crate::search::update(c, &refs)?;
            Ok(item)
        })
        .unwrap();
    let d = state.with_db(|c| crate::library::item_get(c, item)).unwrap();
    assert_eq!(d.title.as_deref(), Some("A Quiet Valley"));
    assert_eq!(d.creators.len(), 2);
    assert_eq!(d.container_title.as_deref(), Some("Journal of Valleys"), "刊名存进了条目");
    // 材料换成了附件：块和编号不变、块带附件号、不再能导入
    let m2 = state.with_db(|c| store::material_get(c, &m.uid)).unwrap();
    assert_eq!(m2.source_kind.as_deref(), Some("attachment"));
    assert_eq!((m2.item, m2.to_library.clone()), (Some(item), None));
    let after = state.with_db(|c| passages::all(c, m2.id)).unwrap();
    assert_eq!(after.iter().map(|p| (p.id, p.text.clone())).collect::<Vec<_>>(), before.iter().map(|p| (p.id, p.text.clone())).collect::<Vec<_>>());
    assert!(after.iter().all(|p| p.attachment.is_some()));
    // 再种同一个文件：认得是文献库那一份
    assert_eq!(folders::plant_one(&state, &kb, &path.to_string_lossy()).status, "same");
    assert!(state.with_db(|c| to_library::plan(c, &state.paths.root, &m.uid)).is_err());
}

#[test]
fn model_replies_and_paper_pages_become_item_fields() {
    assert!(to_library::meta_of_json("没认出来").is_none());
    assert!(to_library::meta_of_json(r#"{"title": ""}"#).is_none());
    let m = to_library::meta_of_json(r#"{"itemType": "magazine", "title": "题名", "creators": [{"lastName": "国务院发展研究中心"}]}"#).unwrap();
    assert_eq!(m.item_type, "journalArticle");
    assert_eq!(m.creators[0].literal.as_deref(), Some("国务院发展研究中心"));
    let paper = json!({
        "title": "Political Efficacy Revisited", "authors": [{"name": "Jane Doe", "affiliations": []}, {"name": "John Roe", "affiliations": []}],
        "journal": "Political Behavior", "volume": "44", "issue": "2", "pages": "583–589", "published": "2022/05/01", "doi": "10.1007/s11109-020-09999-1",
        "pdf_url": "https://example.org/a.pdf", "ids": [{"scheme": "issn", "value": "0190-9320"}], "keywords": [], "abstract": "We revisit."
    });
    let m = to_library::meta_of_paper(&paper, Some("https://example.org/a")).unwrap();
    assert_eq!(m.item_type, "journalArticle");
    assert_eq!(m.fields["DOI"], "10.1007/s11109-020-09999-1");
    assert_eq!(m.fields["container"], "Political Behavior");
    assert_eq!(m.fields["url"], "https://example.org/a");
    assert_eq!((m.creators[0].family.as_deref(), m.creators[0].given.as_deref()), (Some("Doe"), Some("Jane")));
    let arxiv = to_library::meta_of_paper(&json!({ "title": "A Preprint", "authors": [], "ids": [{"scheme": "arxiv", "value": "2401.00001"}] }), None).unwrap();
    assert_eq!(arxiv.item_type, "preprint");
    assert_eq!(arxiv.fields["extra"], "arXiv: 2401.00001");
}

#[test]
fn a_paper_page_in_the_kb_becomes_an_item() {
    let (_dir, state, kb) = app("kb-paper-to-library");
    let page = state
        .with_db(|c| {
            let paper = json!({ "title": "Trust and Turnout", "authors": [{"name": "Jane Doe", "affiliations": []}], "journal": "Electoral Studies", "doi": "10.1016/j.electstud.2020.102233", "ids": [], "keywords": [] });
            let p = crate::web::store::NewPage { url: "https://example.org/trust", final_url: "https://example.org/trust", title: "Trust and Turnout", sha256: "abc", ext: "html", kind: "html", fetched_at: NOW, paper: Some(paper.to_string()), blocks: vec![crate::web::store::NewBlock { role: "body".into(), text: "Abstract. Trust matters.".into(), ..Default::default() }], ..Default::default() };
            crate::web::store::save(c, &p, None)
        })
        .unwrap();
    let m = state.with_db(|c| store::save_web(c, page, &kb, None, NOW)).unwrap();
    assert_eq!(m.to_library.as_deref(), Some("paper"));
    let plan = state.with_db(|c| to_library::plan(c, &state.paths.root, &m.uid)).unwrap();
    let to_library::Plan::Paper { material, paper, url, .. } = plan else { panic!("是文献页") };
    let meta = to_library::meta_of_paper(&paper, url.as_deref()).unwrap();
    let item = state
        .with_db(|c| {
            let (item, refs) = to_library::create_item(c, &meta, None, &m.uid, "paper")?;
            to_library::mark_item(c, material, item)?;
            crate::search::update(c, &refs)?;
            Ok(item)
        })
        .unwrap();
    assert_eq!(state.with_db(|c| to_library::item_by_doi(c, "10.1016/J.ELECTSTUD.2020.102233")).unwrap(), Some(item));
    assert!(state.with_db(|c| crate::library::item_get(c, item)).unwrap().container_title.is_some(), "刊名存进了条目");
    let m2 = state.with_db(|c| store::material_get(c, &m.uid)).unwrap();
    assert_eq!((m2.item, m2.to_library), (Some(item), None));
    let src = state.with_db(|c| super::retrieve::source(c, m2.id)).unwrap();
    assert_eq!(src.item, Some(item), "页边注能一步到文献库");
}

/// 1.3.0 第 6 期在开发版里看到的：文件夹里的 EPUB 种不进来（「备份失败：cannot VACUUM from within a transaction」）。
/// 书要先做「导入前」备份，种的时候整个在一个事务里；单元测试用内存库、不走事务，没看出来。这里走 App 的路（文件库、`plant_all`）
#[test]
fn an_epub_in_a_folder_is_planted_and_replanted_after_a_change() {
    let (dir, state, kb) = app("kb-folder-epub");
    let f = dir.join("书");
    std::fs::create_dir_all(&f).unwrap();
    std::fs::write(f.join("国富论.epub"), concept_engine::fixture::chinese_epub()).unwrap();
    write(&f.join("读后感.md"), "# 读后感\n\n分工受市场范围限制。\n");
    let f = f.canonicalize().unwrap();
    let backups = || std::fs::read_dir(&state.paths.backups).map(|d| d.count()).unwrap_or(0);
    let got = plant(&state, &f, &kb);
    assert!(got.planted.iter().all(|p| p.status == "new"), "{:?}", got.planted);
    let book = got.planted.iter().find(|p| p.name == "国富论.epub").and_then(|p| p.material.clone()).unwrap();
    assert_eq!((book.kind.as_str(), book.source_kind.as_deref()), ("full", Some("concept_text")));
    assert!(state.with_db(|c| passages::all(c, book.id)).unwrap().len() > 3);
    assert!(backups() >= 1, "种之前有一份「导入前」备份");
    // 换了内容再导一次：同一本书重新解析，材料还是那一份
    std::fs::write(f.join("国富论.epub"), super::tests::pictured_epub(&super::tests::picture_with_words())).unwrap();
    let again = plant(&state, &f, &kb);
    let p = again.planted.iter().find(|p| p.name == "国富论.epub").unwrap();
    assert_eq!((p.status.as_str(), p.material.as_ref().map(|m| m.uid.as_str())), ("updated", Some(book.uid.as_str())), "{:?}", again.planted);
}
