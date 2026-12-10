//! 表格种进知识库（2.0.3）：CSV、TSV、XLSX / XLSM、XLS、XLSB、ODS 交给 engine-excel 读（编码、分隔符、格子显示的样子都由引擎认），
//! Pith 只切块。
//!
//! - **按表、按行切**：每张有内容的表一个标题块（表名，CSV 没有），下面每块是连着的几行，写成 Markdown 表格：第一列「行」是物理行号
//!   （和 Excel 里看到的一样），表头每格写「列字母 列名」（`B 金额`；没认出表头只写列字母），每块都带表头。一块最多 [`BLOCK_ROWS`] 行、
//!   格子的字合计约 [`BLOCK_CHARS`] 字；一行再长也是一整行一块，不拆、格子不截。这一块里全空的列不写（列字母照旧对得上）。
//! - **位置**：`表名 · 第 2–41 行`（CSV 只有一张表，写 `第 2–41 行`）；块的编号是 `表名!起始行`，再种时按它对回。
//! - **表头**：引擎猜的那一行（前 10 行里第一行大半是文字的）不当数据，写进每块的表头；它上面的几行（大标题、说明）单独成块、只写列字母。
//! - **合并的格子**：合并范围里每格都写左上角那格的字（看到的就是这样）。隐藏的行照收，行号后面标「隐藏」；隐藏的表照收。
//!   图表页、空表跳过；全是空的表格报「没有读出文字」。
//! - **上限**：一份最多收 [`MAX_ROWS`] 行、[`MAX_BLOCKS`] 块，超了只收前面的，`meta.kept` 记收了几行、`meta.rows` 一共几行，
//!   材料的副标题写「前 N / M 行」。文件大小照引擎的上限（[`MAX_BYTES`]），引擎拒绝的原样报。
//! - 格子里的换行、连着的空白压成一个空格；`|` 换成全角「｜」（Markdown 表格的分隔）。

use std::collections::{BTreeMap, BTreeSet, HashMap};

use engine_excel::addr::col_name;
use engine_excel::{Book, Open, Read, SheetKind, View, Visibility};
use serde_json::{Value, json};

use super::passages::Block;

/// 认得的扩展名（界面「种进来 › 本机文件…」照这一份，`ipc.ts` 的 `KB_FILE_EXTENSIONS`）
pub const EXTENSIONS: [&str; 7] = ["csv", "tsv", "xlsx", "xlsm", "xls", "xlsb", "ods"];
/// 最大多大（engine-excel 的默认上限）
pub const MAX_BYTES: u64 = 50 * 1024 * 1024;
/// 一份最多收几行（不算表头行）
pub const MAX_ROWS: usize = 20_000;
/// 一份最多切几块（不算表名的标题块）
pub const MAX_BLOCKS: usize = 1_000;
/// 一块最多几行
pub const BLOCK_ROWS: usize = 40;
/// 一块里格子的字合计大约不超过这么多（表头另算；一行本身更长就一行一块）
pub const BLOCK_CHARS: usize = 900;
/// 一次从引擎取多少行（流式读，不整张读进来）
const PAGE: usize = 1_000;

/// 读好的一份表格：标题、元数据、块
pub fn parse(bytes: &[u8], name: &str, stem: String) -> Result<(String, Value, Vec<Block>), String> {
    let book = Book::open(bytes, &Open::new(name)).map_err(|e| format!("「{name}」读不了：{e}"))?;
    let outline = book.outline().map_err(|e| format!("「{name}」读不了：{e}"))?;
    let csv = book.format == engine_excel::Format::Csv;
    let mut cut = Cutter { blocks: Vec::new(), bodies: 0, kept: 0, full: false };
    let mut total = 0usize;
    let mut sheets = Vec::new();
    for s in &outline.sheets {
        if s.kind != SheetKind::Worksheet || s.last_row == 0 {
            continue;
        }
        let data_rows = s.rows.saturating_sub(usize::from(s.header_row.is_some()));
        total += data_rows;
        sheets.push(json!({ "name": s.name, "rows": data_rows, "headerRow": s.header_row, "hidden": s.visibility != Visibility::Visible }));
        if cut.kept >= MAX_ROWS || cut.bodies >= MAX_BLOCKS {
            cut.full = true;
        }
        if cut.full {
            continue;
        }
        let sheet = Sheet { name: if csv { None } else { Some(s.name.clone()) }, header_row: s.header_row, merged: s.merged.clone() };
        if let Some(n) = &sheet.name {
            let text = if s.visibility == Visibility::Visible { n.clone() } else { format!("{n}（隐藏）") };
            cut.blocks.push(Block { role: "heading".into(), unit_label: n.clone(), text, anchor: Some(format!("{n}!")), ..Block::default() });
        }
        cut.sheet(&book, &s.name, &sheet).map_err(|e| format!("「{name}」读不了：{e}"))?;
    }
    let label = book.format.label();
    let format = if csv { "CSV".to_string() } else if let Some(ext) = label.strip_prefix('.') { ext.to_uppercase() } else { label.to_string() };
    let mut meta = json!({ "format": format, "sheets": sheets, "rows": total });
    if let Some(info) = &book.csv {
        meta["encoding"] = json!(info.encoding.label());
        meta["csv"] = json!(info.label());
    }
    if cut.full && cut.kept < total {
        meta["kept"] = json!(cut.kept);
    }
    Ok((stem, meta, cut.blocks))
}

/// 材料副标题后面的「前 N / M 行」（只收了一部分时）
pub fn kept_note(meta: &Value) -> Option<String> {
    let kept = meta["kept"].as_u64()?;
    Some(format!("前 {kept} / {} 行", meta["rows"].as_u64().unwrap_or(kept)))
}

struct Sheet {
    /// CSV 是 None（只有一张表、名字是文件名）
    name: Option<String>,
    header_row: Option<u32>,
    merged: Vec<engine_excel::Area>,
}

/// 读到的一行：行号、隐藏、每列的字（空的不记）
struct Line {
    row: u32,
    hidden: bool,
    cells: BTreeMap<u32, String>,
    chars: usize,
}

struct Cutter {
    blocks: Vec<Block>,
    /// 写了几块（不算表名）
    bodies: usize,
    kept: usize,
    full: bool,
}

impl Cutter {
    fn sheet(&mut self, book: &Book, sheet_name: &str, s: &Sheet) -> engine_excel::Result<()> {
        // 合并范围左上角那格的字：范围里别的格子照它写
        let mut tops: HashMap<(u32, u32), String> = HashMap::new();
        let mut header: BTreeMap<u32, String> = BTreeMap::new();
        let none: BTreeMap<u32, String> = BTreeMap::new();
        let mut pending: Vec<Line> = Vec::new();
        let mut before_header = s.header_row.is_some();
        let mut from = 1u32;
        loop {
            let got = book.read(&Read { sheet: sheet_name.to_string(), rows: Some(format!("{from}-")), view: View::Cells, limit: Some(PAGE), max_chars: Some(100_000), header_row: s.header_row, ..Read::default() })?;
            for r in &got.rows {
                let mut cells: BTreeMap<u32, String> = BTreeMap::new();
                for c in &r.cells {
                    let t = clean(&c.display());
                    if s.merged.iter().any(|m| m.first_col == c.col && m.first_row == r.row) {
                        tops.insert((c.col, r.row), t.clone());
                    }
                    if !t.is_empty() {
                        cells.insert(c.col, t);
                    }
                }
                for m in s.merged.iter().filter(|m| m.first_row <= r.row && r.row <= m.last_row) {
                    let Some(t) = tops.get(&(m.first_col, m.first_row)).filter(|t| !t.is_empty()) else { continue };
                    for col in m.first_col..=m.last_col {
                        cells.entry(col).or_insert_with(|| t.clone());
                    }
                }
                if cells.is_empty() {
                    continue;
                }
                if Some(r.row) == s.header_row {
                    self.flush(&mut pending, s, &none);
                    header = cells;
                    before_header = false;
                    continue;
                }
                if self.kept >= MAX_ROWS || self.bodies >= MAX_BLOCKS {
                    self.full = true;
                    break;
                }
                let chars = cells.values().map(|t| t.chars().count() + 3).sum::<usize>() + 8;
                let rows_chars: usize = pending.iter().map(|l| l.chars).sum();
                if !pending.is_empty() && (pending.len() >= BLOCK_ROWS || rows_chars + chars > BLOCK_CHARS) {
                    self.flush(&mut pending, s, if before_header { &none } else { &header });
                    if self.bodies >= MAX_BLOCKS {
                        self.full = true;
                        break;
                    }
                }
                self.kept += 1;
                pending.push(Line { row: r.row, hidden: r.hidden, cells, chars });
            }
            if self.full {
                break;
            }
            match got.next.as_deref().and_then(|n| n.split(['-', ':']).next()?.trim().parse::<u32>().ok()) {
                Some(n) if n > from => from = n,
                _ => break,
            }
        }
        self.flush(&mut pending, s, if before_header { &none } else { &header });
        Ok(())
    }

    /// 攒着的几行写成一块
    fn flush(&mut self, pending: &mut Vec<Line>, s: &Sheet, header: &BTreeMap<u32, String>) {
        if pending.is_empty() {
            return;
        }
        let rows = std::mem::take(pending);
        let cols: BTreeSet<u32> = rows.iter().flat_map(|l| l.cells.keys().copied()).collect();
        let head: Vec<String> = cols.iter().map(|c| match header.get(c) { Some(h) => format!("{} {h}", col_name(*c)), None => col_name(*c) }).collect();
        let mut text = format!("| 行 | {} |\n| --- |{}", head.join(" | "), " --- |".repeat(cols.len()));
        for l in &rows {
            let cells: Vec<&str> = cols.iter().map(|c| l.cells.get(c).map(String::as_str).unwrap_or("")).collect();
            text.push_str(&format!("\n| {}{} | {} |", l.row, if l.hidden { "（隐藏）" } else { "" }, cells.join(" | ")));
        }
        let (first, last) = (rows[0].row, rows[rows.len() - 1].row);
        let span = if first == last { format!("第 {first} 行") } else { format!("第 {first}–{last} 行") };
        let (loc, label, anchor) = match &s.name {
            Some(n) => (format!("{n} · {span}"), n.clone(), format!("{n}!{first}")),
            None => (span, String::new(), format!("!{first}")),
        };
        self.blocks.push(Block { role: "body".into(), unit_label: label, text, anchor: Some(anchor), loc, ..Block::default() });
        self.bodies += 1;
    }
}

/// 一格的字：压成一行，`|` 换成全角
fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").replace('|', "｜")
}

#[cfg(test)]
pub mod tests {
    use engine_word::package::Package;

    /// 一张表：名字、行（空字符串是空格子；能当数的写成数）、合并的范围、隐藏的行号
    pub type Sheet<'a> = (&'a str, &'a [&'a [&'a str]], &'a [&'a str], &'a [u32]);

    /// 测试用的多表 XLSX
    pub fn xlsx(sheets: &[Sheet]) -> Vec<u8> {
        let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
        let decl = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
        let mut pkg = Package::new();
        let overrides: String = (1..=sheets.len()).map(|i| format!("<Override PartName=\"/xl/worksheets/sheet{i}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>")).collect();
        pkg.set("[Content_Types].xml", format!("{decl}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>{overrides}</Types>").into_bytes());
        pkg.set("_rels/.rels", format!("{decl}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>").into_bytes());
        let list: String = sheets.iter().enumerate().map(|(i, s)| format!("<sheet name=\"{}\" sheetId=\"{}\" r:id=\"rId{}\"/>", esc(s.0), i + 1, i + 1)).collect();
        pkg.set("xl/workbook.xml", format!("{decl}<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets>{list}</sheets></workbook>").into_bytes());
        let rels: String = (1..=sheets.len()).map(|i| format!("<Relationship Id=\"rId{i}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{i}.xml\"/>")).collect();
        pkg.set("xl/_rels/workbook.xml.rels", format!("{decl}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels}</Relationships>").into_bytes());
        for (i, (_, rows, merged, hidden)) in sheets.iter().enumerate() {
            let mut data = String::new();
            for (r, row) in rows.iter().enumerate() {
                let n = r + 1;
                let h = if hidden.contains(&(n as u32)) { " hidden=\"1\"" } else { "" };
                data.push_str(&format!("<row r=\"{n}\"{h}>"));
                for (c, cell) in row.iter().enumerate() {
                    if cell.is_empty() {
                        continue;
                    }
                    let at = format!("{}{n}", (b'A' + c as u8) as char);
                    if cell.parse::<f64>().is_ok() {
                        data.push_str(&format!("<c r=\"{at}\"><v>{cell}</v></c>"));
                    } else {
                        data.push_str(&format!("<c r=\"{at}\" t=\"inlineStr\"><is><t>{}</t></is></c>", esc(cell)));
                    }
                }
                data.push_str("</row>");
            }
            let merges = if merged.is_empty() { String::new() } else { format!("<mergeCells count=\"{}\">{}</mergeCells>", merged.len(), merged.iter().map(|m| format!("<mergeCell ref=\"{m}\"/>")).collect::<String>()) };
            pkg.set(&format!("xl/worksheets/sheet{}.xml", i + 1), format!("{decl}<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>{data}</sheetData>{merges}</worksheet>").into_bytes());
        }
        pkg.write().unwrap()
    }
}
