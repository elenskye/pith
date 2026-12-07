//! 表格种进知识库（2.0.3，`kb::tables`）：CSV（UTF-8、GBK）、TSV、多表 XLSX 的块、位置、表头；检索、`kb_read`；再种；上限；
//! 模型用 `FILE-n` 调 `excel_*`。暂存箱、`kb_add` 的在 `project/tests.rs`。

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rusqlite::Connection;

use super::passages::{self, Passage};
use super::{files, read, retrieve, store, tables};
use crate::db::tests::memory_db;
use crate::local::{LocalModels, Mode};

const NOW: &str = "2026-12-07T10:00:00.000Z";

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pith-kbtables-{name}-{}", crate::common::new_uid().unwrap()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn read_file(dir: &Path, name: &str, bytes: &[u8]) -> files::Read {
    let p = dir.join(name);
    std::fs::write(&p, bytes).unwrap();
    files::read(&p).unwrap()
}

fn plant(c: &Connection, root: &Path, path: &Path, kb: &str) -> files::Planted {
    let r = files::read(path).unwrap();
    files::store_at(root).put(&r.bytes, &r.ext).unwrap();
    files::plant(c, root, &r, kb, NOW).unwrap()
}

fn shown(r: &files::Read) -> Vec<(&str, &str, &str)> {
    r.blocks.iter().map(|b| (b.role.as_str(), b.loc.as_str(), b.text.as_str())).collect()
}

#[test]
fn csv_tsv_and_gbk_are_cut_by_rows_with_the_header_in_every_block() {
    let dir = tmp("csv");
    let csv = read_file(&dir, "城市数据.csv", "城市,人口（万）,备注\n示例市,120,\"沿海，\n有港口\"\n样本市,85,a|b\n".as_bytes());
    assert_eq!((csv.format, csv.format.kind(), csv.format.label(), csv.title.as_str()), (files::Format::Table, "file", "表格", "城市数据"));
    assert_eq!(
        shown(&csv),
        [("body", "第 2–3 行", "| 行 | A 城市 | B 人口（万） | C 备注 |\n| --- | --- | --- | --- |\n| 2 | 示例市 | 120 | 沿海， 有港口 |\n| 3 | 样本市 | 85 | a｜b |")],
        "CSV 不写表名；格子里的换行压成空格，竖线换成全角"
    );
    assert_eq!((csv.meta["format"].as_str(), csv.meta["rows"].as_u64()), (Some("CSV"), Some(2)));
    assert_eq!(csv.blocks[0].anchor.as_deref(), Some("!2"));
    // GBK 的 CSV：编码交给引擎认
    let (gbk, _, _) = encoding_rs::GBK.encode("地区,季度,岗位数\n华东,2024Q4,48200\n华南,2024Q4,61500\n");
    let g = read_file(&dir, "岗位.csv", &gbk);
    assert!(g.blocks[0].text.contains("| 2 | 华东 | 2024Q4 | 48200 |"), "{}", g.blocks[0].text);
    assert!(g.meta["encoding"].as_str().unwrap().starts_with("GBK"), "{}", g.meta);
    // TSV
    let t = read_file(&dir, "访谈.tsv", "编号\t受访者\t要点\n1\t甲\t觉得投票没用\n".as_bytes());
    assert_eq!(t.blocks[0].text, "| 行 | A 编号 | B 受访者 | C 要点 |\n| --- | --- | --- | --- |\n| 2 | 1 | 甲 | 觉得投票没用 |");
    // 没有表头（第一行就是数，引擎认不出表头）：表头只写列字母。CSV 的格子都是文字，表头照引擎猜的
    let n = read_file(&dir, "数.xlsx", &tables::tests::xlsx(&[("Sheet1", &[&["1", "2"], &["3", "4"]], &[], &[])]));
    assert_eq!(n.blocks[1].text, "| 行 | A | B |\n| --- | --- | --- |\n| 1 | 1 | 2 |\n| 2 | 3 | 4 |");
    // 空的
    std::fs::write(dir.join("空.csv"), ",,\n,,\n").unwrap();
    assert!(files::read(&dir.join("空.csv")).unwrap_err().contains("没有读出文字"));
    // 太大的照上限报，不读
    let big = std::fs::File::create(dir.join("大.csv")).unwrap();
    big.set_len(tables::MAX_BYTES + 1).unwrap();
    assert!(files::read(&dir.join("大.csv")).unwrap_err().contains("太大了"));
}

#[test]
fn several_sheets_title_rows_merged_cells_hidden_rows_and_long_tables() {
    let dir = tmp("xlsx");
    let long: Vec<Vec<String>> = (1..=45).map(|i| vec![format!("项目{i}"), format!("{}", i * 10)]).collect();
    let mut rows: Vec<&[&str]> = vec![&["项目", "金额"]];
    let owned: Vec<Vec<&str>> = long.iter().map(|r| r.iter().map(String::as_str).collect()).collect();
    rows.extend(owned.iter().map(|r| r.as_slice()));
    let bytes = tables::tests::xlsx(&[
        ("说明", &[&["2024 年预算表"], &["地区", "季度", "金额"], &["华东", "Q1", "100"], &["", "Q2", "120"], &["华南", "Q1", "90"]], &["A3:A4"], &[5]),
        ("空表", &[], &[], &[]),
        ("明细", &rows, &[], &[]),
    ]);
    let r = read_file(&dir, "预算.xlsx", &bytes);
    let got = shown(&r);
    assert_eq!(got[0], ("heading", "", "说明"));
    assert_eq!(got[1], ("body", "说明 · 第 1 行", "| 行 | A |\n| --- | --- |\n| 1 | 2024 年预算表 |"), "表头上面的大标题单独一块，只写列字母");
    assert_eq!(
        got[2],
        ("body", "说明 · 第 3–5 行", "| 行 | A 地区 | B 季度 | C 金额 |\n| --- | --- | --- | --- |\n| 3 | 华东 | Q1 | 100 |\n| 4 | 华东 | Q2 | 120 |\n| 5（隐藏） | 华南 | Q1 | 90 |"),
        "合并的格子每行都写；隐藏的行照收、标出来"
    );
    assert_eq!(got[3], ("heading", "", "明细"), "空表跳过");
    // 长表：每块最多 BLOCK_ROWS 行，每块都带表头；位置是物理行号
    assert_eq!(got.len(), 6);
    assert_eq!(got[4].1, format!("明细 · 第 2–{} 行", tables::BLOCK_ROWS + 1));
    assert_eq!(got[5].1, format!("明细 · 第 {}–46 行", tables::BLOCK_ROWS + 2));
    assert!(got[5].2.starts_with("| 行 | A 项目 | B 金额 |") && got[5].2.ends_with("| 46 | 项目45 | 450 |"), "{}", got[5].2);
    assert_eq!(r.blocks[4].unit_label, "明细", "一张表是一章");
    assert_eq!(r.blocks[5].anchor.as_deref(), Some(&*format!("明细!{}", tables::BLOCK_ROWS + 2)));
    assert_eq!((r.meta["format"].as_str(), r.meta["rows"].as_u64()), (Some("XLSX"), Some(49)));
    // 一行很长：一行一块，格子不截
    let wide = "很长的一格。".repeat(400);
    let w = read_file(&dir, "宽.csv", format!("题目,回答\n一,{wide}\n二,短\n").as_bytes());
    assert_eq!(w.blocks.len(), 2);
    assert!(w.blocks[0].text.contains(&wide) && w.blocks[0].loc == "第 2 行" && w.blocks[1].loc == "第 3 行");
}

#[test]
fn a_huge_table_keeps_the_first_rows_and_says_so() {
    let (dir, root) = (tmp("huge"), tmp("huge-root"));
    let body: String = std::iter::once("编号,值\n".to_string()).chain((1..=tables::MAX_ROWS + 30).map(|i| format!("{i},{}\n", i * 2))).collect();
    let p = dir.join("大表.csv");
    std::fs::write(&p, body).unwrap();
    let r = files::read(&p).unwrap();
    assert_eq!((r.meta["kept"].as_u64(), r.meta["rows"].as_u64()), (Some(tables::MAX_ROWS as u64), Some(tables::MAX_ROWS as u64 + 30)));
    assert!(r.blocks.last().unwrap().loc.ends_with(&format!("–{} 行", tables::MAX_ROWS + 1)), "收到第 MAX_ROWS 行（物理行号多一行表头）");
    assert!(r.blocks.iter().all(|b| b.text.lines().count() <= tables::BLOCK_ROWS + 2));
    let c = memory_db();
    let kb = store::kb_create(&c, "k", "", NOW).unwrap();
    let m = plant(&c, &root, &p, &kb).material.unwrap();
    assert_eq!(m.sub, format!("表格 · 大表.csv · 前 {} / {} 行", tables::MAX_ROWS, tables::MAX_ROWS + 30));
    // 很宽的表：块数到上限也停
    let wide: String = std::iter::once("a,b\n".to_string()).chain((1..=tables::MAX_BLOCKS + 5).map(|i| format!("{i},{}\n", "字".repeat(tables::BLOCK_CHARS)))).collect();
    let q = dir.join("宽表.csv");
    std::fs::write(&q, wide).unwrap();
    let w = files::read(&q).unwrap();
    assert_eq!((w.blocks.len(), w.meta["kept"].as_u64()), (tables::MAX_BLOCKS, Some(tables::MAX_BLOCKS as u64)));
}

#[test]
fn planted_tables_are_found_read_and_replanted_like_other_files() {
    let c = memory_db();
    let kb = store::kb_create(&c, "数据", "", NOW).unwrap();
    let (dir, root) = (tmp("plant"), tmp("plant-root"));
    let path = dir.join("调查.xlsx");
    let rows = |q2: &str| -> Vec<u8> {
        tables::tests::xlsx(&[
            ("受访者", &[&["编号", "城市", "政治效能感"], &["1", "示例市", "高"], &["2", "样本市", "低"]], &[], &[]),
            ("问卷", &[&["题号", "题目"], &["Q1", "你觉得投票有用吗"], &["Q2", q2]], &[], &[]),
        ])
    };
    std::fs::write(&path, rows("你关心地方选举吗")).unwrap();
    let first = plant(&c, &root, &path, &kb);
    let m = first.material.unwrap();
    assert_eq!((first.status.as_str(), m.kind.as_str(), m.sub.as_str(), m.passages), ("new", "file", "表格 · 调查.xlsx", 4));
    let ps: Vec<Passage> = passages::all(&c, m.id).unwrap();
    let f = files::of_material(&c, &m.uid).unwrap().unwrap();
    assert_eq!(f.format, "table");
    // 检索：命中的块写着表名和行号、带表头，FILE 编号给 excel_* 用
    let db = Mutex::new(c);
    let off = LocalModels::new(Mode::Off, PathBuf::from("/nonexistent"));
    let found = crate::chat::env::kb_search_in(&db, &off, &[], "地方选举", 5, || {}).unwrap();
    let body = ps.iter().find(|p| p.loc == "问卷 · 第 2–3 行").unwrap();
    assert!(found.text.contains(&format!("[P{}] 《调查》 表格 · 调查.xlsx [材料 {} · FILE-{}] · 问卷 · 第 2–3 行\n| 行 | A 题号 | B 题目 |", body.id, m.id, f.id)), "{}", found.text);
    let c = db.into_inner().unwrap();
    // kb_read：目录按表；读一张表
    let outline = read::read(&c, &read::Req { material: Some(m.id), ..Default::default() }).unwrap();
    assert!(outline.contains("受访者") && outline.contains("问卷"), "{outline}");
    let sheet = read::read(&c, &read::Req { material: Some(m.id), chapter: Some("受访者".into()), ..Default::default() }).unwrap();
    assert!(sheet.contains("受访者 · 第 2–3 行\n| 行 | A 编号 | B 城市 | C 政治效能感 |") && sheet.contains("| 3 | 2 | 样本市 | 低 |"), "{sheet}");
    assert!(retrieve::list_materials(&c, &[]).unwrap().contains(&format!("[材料 {} · FILE-{}] 本机文件 《调查》", m.id, f.id)));
    // 原文件改了一格、再种：同一份材料，没改的那张表的块 id 不变
    std::fs::write(&path, rows("你关心区里的选举吗")).unwrap();
    let again = plant(&c, &root, &path, &kb);
    assert_eq!((again.status.as_str(), again.material.unwrap().uid), ("updated", m.uid.clone()));
    let after = passages::all(&c, m.id).unwrap();
    assert_eq!(after.iter().map(|p| p.id).collect::<Vec<_>>(), ps.iter().map(|p| p.id).collect::<Vec<_>>(), "按「表名!起始行」对回");
    assert!(after.iter().any(|p| p.text.contains("区里的选举")));
    // 同样的内容换个名字：还是那一份
    let copy = dir.join("副本.xlsx");
    std::fs::copy(&path, &copy).unwrap();
    assert_eq!(plant(&c, &root, &copy, &kb).status, "same");
    assert_eq!(c.query_row("SELECT COUNT(*) FROM kb_materials", [], |r| r.get::<_, i64>(0)).unwrap(), 1);

    // 模型用 FILE 编号调 excel_*（走装好的 engine，没装就跳过）
    let Some(catalog) = crate::engines::installed_for_tests(false) else { return };
    let db = Mutex::new(c);
    let kit = crate::engines::Caller {
        catalog: std::sync::Arc::new(catalog),
        resolve: Box::new(|id: &str| {
            let n: i64 = id.trim().strip_prefix("FILE-").and_then(|n| n.parse().ok()).ok_or("要写 FILE-3")?;
            super::Db::with(&db, |c| files::tool_file(c, &root, n, &[]))
        }),
        mathpix: Box::new(|| None),
        meter: None,
        images: root.join("chat-images"),
        ledger: Some("off".into()),
    };
    let go = || false;
    let call = |name: &str, input: serde_json::Value| kit.call(name, &input, false, &go, &|_| false).map(|s| s.text);
    let file = files::file_id(f.id);
    let got = call("excel_read", serde_json::json!({ "file": file, "sheet": "问卷", "rows": "3" })).unwrap();
    assert!(got.contains("区里的选举"), "{got}");
    let hit = call("excel_find", serde_json::json!({ "file": file, "query": "样本市" })).unwrap();
    assert!(hit.contains("B3"), "{hit}");
}

/// `/organize`：暂存箱里的 CSV 不再跳过，照别的文件种进去、挪到 organized/
#[test]
fn the_inbox_plants_a_csv_instead_of_skipping_it() {
    use crate::project::inbox;
    let (project, data) = (tmp("inbox-proj"), tmp("inbox-data"));
    let paths = crate::paths::DataPaths::new(data);
    std::fs::create_dir_all(project.join(inbox::DIR)).unwrap();
    std::fs::write(project.join(inbox::DIR).join("就业统计.csv"), "城市,失业率\n示例市,4.1%\n").unwrap();
    std::fs::write(project.join(inbox::DIR).join("就业统计.csv.md"), "来源：https://example.org/stats\n").unwrap();
    let scanned = inbox::scan(&project);
    assert_eq!((scanned[0].format, scanned[0].sha.is_some()), (Some(files::Format::Table), true));
    let c = memory_db();
    let kb = store::kb_create(&c, "就业", "", NOW).unwrap();
    let listed = inbox::list(&c, scanned).unwrap();
    assert_eq!(listed[0].format.as_deref(), Some("表格"));
    let prep = inbox::prepare(&paths.root, &project, "就业统计.csv").unwrap();
    let got = inbox::plant(&c, &paths, &project, prep, &kb, NOW).unwrap();
    assert_eq!((got.status.as_str(), got.title.as_str()), ("new", "就业统计"));
    assert!(inbox::names(&project).is_empty(), "挪进了 organized/");
    let text: String = c.query_row("SELECT text FROM passages WHERE role = 'body'", [], |r| r.get(0)).unwrap();
    assert_eq!(text, "| 行 | A 城市 | B 失业率 |\n| --- | --- | --- |\n| 2 | 示例市 | 4.1% |");
}

/// `kb_add` 给项目里的 CSV：和别的文件一样算计划、照做
#[test]
fn kb_add_plants_a_project_csv() {
    let dir = crate::db::tests::temp_dir("kb-add-csv");
    let state = crate::AppState::init(crate::paths::DataPaths::new(dir.join("data")));
    state.with_db(|c| store::kb_create(c, "就业", "", NOW).map(|_| ())).unwrap();
    let root = dir.join("proj");
    std::fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    std::fs::write(root.join("岗位.tsv"), "城市\t岗位数\n示例市\t48200\n").unwrap();
    let files = crate::project::read::Files::new(vec![(root.clone(), true)]);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let d = crate::chat::changes::Doer { state: &state, conversation: None, files: Some(&files), fetch: &|_| Err("不取网页".into()), starter: None, planted: &|| {}, cancel: &cancel };
    let plan = crate::chat::changes::plan(&d, "kb_add", &serde_json::json!({ "kb": "就业", "path": "岗位.tsv" })).unwrap();
    crate::chat::changes::apply(&d, &plan, &[]).unwrap();
    let (sub, text): (String, String) = state
        .with_db(|c| c.query_row("SELECT m.sub, p.text FROM kb_materials m JOIN passages p ON p.material_id = m.id WHERE p.role = 'body'", [], |r| Ok((r.get(0)?, r.get(1)?))).map_err(crate::common::err))
        .unwrap();
    assert_eq!(sub, "表格 · 岗位.tsv");
    assert_eq!(text, "| 行 | A 城市 | B 岗位数 |\n| --- | --- | --- |\n| 2 | 示例市 | 48200 |");
}

/// 种文件夹：表格和别的文件一起列出来、种进去
#[test]
fn a_folder_plants_its_tables_too() {
    let dir = crate::db::tests::temp_dir("kb-folder-tables");
    let state = crate::AppState::init(crate::paths::DataPaths::new(dir.join("data")));
    let kb = state.with_db(|c| store::kb_create(c, "数据", "", NOW)).unwrap();
    let f = dir.join("数据");
    std::fs::create_dir_all(&f).unwrap();
    std::fs::write(f.join("笔记.md"), "# 笔记\n\n读表的笔记。\n").unwrap();
    std::fs::write(f.join("城市.csv"), "城市,人口\n示例市,120\n").unwrap();
    std::fs::write(f.join("预算.xlsx"), tables::tests::xlsx(&[("支出", &[&["项目", "金额"], &["房租", "3000"]], &[], &[])])).unwrap();
    let f = f.canonicalize().unwrap();
    let scan = state.with_db(|c| super::folders::scan(c, &f)).unwrap();
    assert_eq!(scan.todo.iter().map(|e| e.rel.as_str()).collect::<Vec<_>>(), ["城市.csv", "笔记.md", "预算.xlsx"]);
    let paths: Vec<String> = scan.todo.iter().map(|e| e.path.clone()).collect();
    let done = super::folders::plant_all(&state, &scan.folder, &kb, &paths, &std::sync::atomic::AtomicBool::new(false), &mut |_, _, _| {}).unwrap();
    assert!(done.planted.iter().all(|p| p.status == "new"), "{:?}", done.planted);
    let locs: Vec<String> = state.with_db(|c| c.prepare("SELECT loc FROM passages WHERE role = 'body' ORDER BY id").and_then(|mut s| s.query_map([], |r| r.get(0))?.collect()).map_err(crate::common::err)).unwrap();
    assert!(locs.contains(&"第 2 行".to_string()) && locs.contains(&"支出 · 第 2 行".to_string()), "{locs:?}");
}
