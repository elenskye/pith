//! 表格进原文层（2.0.3，`kb::tables`）：CSV（UTF-8、GBK）、TSV、多表 XLSX 的块、位置、表头；检索、`pith_read_source`；再种；上限；
//! 模型用 `FILE-n` 调 `excel_*`。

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
    files::read(&p, None).unwrap().unwrap()
}

fn plant(c: &Connection, root: &Path, path: &Path) -> store::Material {
    let studio = crate::studio::resolve(c, root);
    let rel = format!("Sources/Files/{}", path.file_name().unwrap().to_string_lossy());
    let dest = studio.abs(&rel).unwrap();
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
    std::fs::copy(path, &dest).unwrap();
    let r = files::read(&dest, None).unwrap().unwrap();
    let old = files::at_path(c, &dest.to_string_lossy(), &rel).unwrap();
    files::plant(c, &studio, &r, &rel, old.as_ref(), NOW).map(|(m, swap)| { swap.done(&studio); m }).unwrap()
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
    assert!(files::read(&dir.join("空.csv"), None).unwrap_err().contains("没有读出文字"));
    // 太大的照上限报，不读
    let big = std::fs::File::create(dir.join("大.csv")).unwrap();
    big.set_len(tables::MAX_BYTES + 1).unwrap();
    assert!(files::read(&dir.join("大.csv"), None).unwrap_err().contains("太大了"));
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
    let r = files::read(&p, None).unwrap().unwrap();
    assert_eq!((r.meta["kept"].as_u64(), r.meta["rows"].as_u64()), (Some(tables::MAX_ROWS as u64), Some(tables::MAX_ROWS as u64 + 30)));
    assert!(r.blocks.last().unwrap().loc.ends_with(&format!("–{} 行", tables::MAX_ROWS + 1)), "收到第 MAX_ROWS 行（物理行号多一行表头）");
    assert!(r.blocks.iter().all(|b| b.text.lines().count() <= tables::BLOCK_ROWS + 2));
    let c = memory_db();
    let m = plant(&c, &root, &p);
    assert_eq!(m.sub, format!("表格 · 大表.csv · 前 {} / {} 行", tables::MAX_ROWS, tables::MAX_ROWS + 30));
    // 很宽的表：块数到上限也停
    let wide: String = std::iter::once("a,b\n".to_string()).chain((1..=tables::MAX_BLOCKS + 5).map(|i| format!("{i},{}\n", "字".repeat(tables::BLOCK_CHARS)))).collect();
    let q = dir.join("宽表.csv");
    std::fs::write(&q, wide).unwrap();
    let w = files::read(&q, None).unwrap().unwrap();
    assert_eq!((w.blocks.len(), w.meta["kept"].as_u64()), (tables::MAX_BLOCKS, Some(tables::MAX_BLOCKS as u64)));
}

#[test]
fn planted_tables_are_found_read_and_replanted_like_other_files() {
    let c = memory_db();
    let (dir, root) = (tmp("plant"), tmp("plant-root"));
    let path = dir.join("调查.xlsx");
    let rows = |q2: &str| -> Vec<u8> {
        tables::tests::xlsx(&[
            ("受访者", &[&["编号", "城市", "政治效能感"], &["1", "示例市", "高"], &["2", "样本市", "低"]], &[], &[]),
            ("问卷", &[&["题号", "题目"], &["Q1", "你觉得投票有用吗"], &["Q2", q2]], &[], &[]),
        ])
    };
    std::fs::write(&path, rows("你关心地方选举吗")).unwrap();
    let m = plant(&c, &root, &path);
    assert_eq!((m.kind.as_str(), m.sub.as_str(), m.passages), ("file", "表格 · 调查.xlsx", 4));
    let ps: Vec<Passage> = passages::all(&c, m.id).unwrap();
    let f = files::of_material(&c, &m.uid).unwrap().unwrap();
    assert_eq!(f.format, "table");
    // 检索：命中的块写着表名和行号、带表头，FILE 编号给 excel_* 用
    let db = Mutex::new(c);
    let off = LocalModels::new(Mode::Off, PathBuf::from("/nonexistent"));
    let found = retrieve::search(&db, &off, "地方选举", 5).unwrap();
    let found_text: String = found.hits.iter().map(retrieve::hit_text).collect();
    let body = ps.iter().find(|p| p.loc == "问卷 · 第 2–3 行").unwrap();
    assert!(found_text.contains(&format!("[P{}] 《调查》 表格 · 调查.xlsx [材料 {} · FILE-{}] · 问卷 · 第 2–3 行\n| 行 | A 题号 | B 题目 |", body.id, m.id, f.id)), "{found_text}");
    let c = db.into_inner().unwrap();
    // pith_read_source：目录按表；读一张表
    let outline = read::read_with_pages(&c, &read::Req { material: Some(m.id), ..Default::default() }, None).map(|r| r.0).unwrap();
    assert!(outline.contains("受访者") && outline.contains("问卷"), "{outline}");
    let sheet = read::read_with_pages(&c, &read::Req { material: Some(m.id), chapter: Some("受访者".into()), ..Default::default() }, None).map(|r| r.0).unwrap();
    assert!(sheet.contains("受访者 · 第 2–3 行\n| 行 | A 编号 | B 城市 | C 政治效能感 |") && sheet.contains("| 3 | 2 | 样本市 | 低 |"), "{sheet}");
    assert!(retrieve::list_materials(&c).unwrap().contains(&format!("[材料 {} · FILE-{}] 本机文件 《调查》", m.id, f.id)));
    // 原文件改了一格、再种：同一份材料，没改的那张表的块 id 不变
    std::fs::write(&path, rows("你关心区里的选举吗")).unwrap();
    let again = plant(&c, &root, &path);
    assert_eq!(again.uid, m.uid);
    let after = passages::all(&c, m.id).unwrap();
    assert_eq!(after.iter().map(|p| p.id).collect::<Vec<_>>(), ps.iter().map(|p| p.id).collect::<Vec<_>>(), "按「表名!起始行」对回");
    assert!(after.iter().any(|p| p.text.contains("区里的选举")));
    // 再收一次没改的：还是那一份
    assert_eq!(plant(&c, &root, &path).uid, m.uid);
    assert_eq!(c.query_row("SELECT COUNT(*) FROM kb_materials", [], |r| r.get::<_, i64>(0)).unwrap(), 1);

    // 模型用 FILE 编号调 excel_*（走装好的 engine，没装就跳过）
    let Some(catalog) = crate::engines::installed_for_tests(false, Some("off".into())) else { return };
    let db = Mutex::new(c);
    let kit = crate::engines::Caller {
        catalog: std::sync::Arc::new(catalog),
        resolve: Box::new(|id: &str| {
            let n: i64 = id.trim().strip_prefix("FILE-").and_then(|n| n.parse().ok()).ok_or("要写 FILE-3")?;
            super::Db::with(&db, |c| files::tool_file(c, &root, n))
        }),
        key: Box::new(|_| Ok(None)),
        meter: None,
        images: root.join("chat-images"),
        ledger: Some("off".into()),
    };
    let go = || false;
    let call = |name: &str, input: serde_json::Value| kit.call(name, &input, false, &go, Some(&|_| false)).map(|s| s.text);
    let file = files::file_id(f.id);
    let got = call("excel_read", serde_json::json!({ "file": file, "sheet": "问卷", "rows": "3" })).unwrap();
    assert!(got.contains("区里的选举"), "{got}");
    let hit = call("excel_find", serde_json::json!({ "file": file, "query": "样本市" })).unwrap();
    assert!(hit.contains("B3"), "{hit}");
}

