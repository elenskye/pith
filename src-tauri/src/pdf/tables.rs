//! 扫描页里的表格：逐行识别只给一行行的字，表格会被打散。看着像有表格的页再交给引擎认一遍行列（`pdf_ocr` 的 `tables`，
//! macOS 26，本机、免费），写成 Markdown 表放回它在页上的位置。
//!
//! - **先看值不值得认**（`tabular`）：引擎没有便宜的预判，这里只看识别出的行和框，不画图、不花时间。
//! - **一行字算进表里**（`placed`）：在表的框里，而且它的字都能在它压着的格子里找到：一格里要连着，数字按整个数比（只放过千分位的逗号、
//!   全角半角），一处格子里的字只认给一行。对不上的行留在正文里：宁可重复，不丢字、不改数字。
//! - **认坏了的不要**（`table_of`）：没有框线的版权页、名单会被硬切成格子，词从中间切断、好几列全空，不如原来的行。
//! - 认不了（系统旧、出错）就照旧只有一行行的字。
//! - 写法照 `kb::tables`：每块带表头，合并的格子每格都写（横跨整行的只写一次），整列空的不写；格里换行的接法照正文
//!   （`kb::pdf::join_lines`），断开的词搜得到。空格子里有墨没认出来的写 `?`（底纹、框线也会算成墨，有字的格子就不标）；
//!   印着的问号是字，不算空。

use std::collections::HashSet;
use std::path::Path;

use engine_pdf::edit::Rect;
use serde_json::Value;

use super::store::LineBox;
use crate::kb::tables::{BLOCK_CHARS, BLOCK_ROWS, clean};

/// 扫描页上的一张表
#[derive(Clone, Debug, PartialEq)]
pub struct PageTable {
    /// 字都进了这张表的行（这一页识别行的下标，从小到大，至少一行）
    pub lines: Vec<usize>,
    /// 写成的 Markdown 表和它在页上的框；行多的切成几段，每段都带表头
    pub parts: Vec<LineBox>,
}

/// 这一块是不是 Markdown 表
pub fn is_table(text: &str) -> bool {
    text.starts_with("| ") && text.lines().nth(1).is_some_and(|l| l.starts_with("| ---"))
}

// ---------- 像不像有表格 ----------

/// 至少几排像表格的一排
const TABULAR_ROWS: usize = 2;

/// 扫歪 90 度的页：字是竖着的
fn sideways(lines: &[LineBox]) -> bool {
    let long: Vec<&LineBox> = lines.iter().filter(|l| l.text.chars().count() >= 4).collect();
    long.iter().filter(|l| l.rect.height > l.rect.width).count() * 2 > long.len()
}

/// 框顺着字从哪到哪、横着字从哪到哪；歪 90 度的页横竖对调
fn spans(r: &Rect, turned: bool) -> ((f64, f64), (f64, f64)) {
    let (x, y) = ((r.x, r.x + r.width), (r.y, r.y + r.height));
    if turned { (y, x) } else { (x, y) }
}

/// 这一页像不像有表格：把同一高度的行归成一排，被空隙分成三段以上、或者两段里有一段很短（数字、「是 / 否」）的算像。
/// 两栏的正文每排也是两段，只有段末几行短，所以还要占分了段的那些排的一半以上
pub fn tabular(lines: &[LineBox]) -> bool {
    let turned = sideways(lines);
    // （顺着字从哪到哪，中线，字高）
    let mut runs: Vec<(f64, f64, f64, f64)> = lines
        .iter()
        .map(|l| {
            let ((from, to), (low, high)) = spans(&l.rect, turned);
            (from, to, (low + high) / 2.0, high - low)
        })
        .collect();
    if runs.is_empty() {
        return false;
    }
    let mut heights: Vec<f64> = runs.iter().map(|r| r.3).collect();
    heights.sort_by(f64::total_cmp);
    let height = heights[heights.len() / 2];
    let width = runs.iter().map(|r| r.1).fold(f64::MIN, f64::max) - runs.iter().map(|r| r.0).fold(f64::MAX, f64::min);
    runs.sort_by(|a, b| a.2.total_cmp(&b.2));
    let (mut split, mut like) = (0, 0);
    for row in runs.chunk_by_mut(|a, b| b.2 - a.2 < height * 0.5) {
        row.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut segments: Vec<(f64, f64)> = Vec::new();
        for r in row.iter() {
            match segments.last_mut() {
                Some(s) if r.0 - s.1 < height * 0.8 => s.1 = s.1.max(r.1),
                _ => segments.push((r.0, r.1)),
            }
        }
        split += usize::from(segments.len() >= 2);
        like += usize::from(segments.len() >= 3 || (segments.len() == 2 && segments.iter().any(|s| s.1 - s.0 < width * 0.3)));
    }
    like >= TABULAR_ROWS && like * 2 >= split
}

// ---------- 认 ----------

/// 认表格的那段是 Swift 写的，并发库按 `@rpath` 弱链接：程序没带 `-rpath /usr/lib/swift`（`build.rs`）时照样能启动，
/// 一调就整个崩掉。照同一个名字试着打开一次，打不开就当这台机器认不了
#[cfg(target_os = "macos")]
fn linked() -> bool {
    static OK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // 名字是写死的 C 字符串；系统自带的库，打开了不关
    *OK.get_or_init(|| !unsafe { libc::dlopen(c"@rpath/libswift_Concurrency.dylib".as_ptr(), libc::RTLD_LAZY) }.is_null())
}

#[cfg(not(target_os = "macos"))]
fn linked() -> bool {
    false
}

/// 认一页的表格（几秒，别拿着库锁调）。`lines` 是这一页识别出的行。这台机器认不了是 None
pub fn recognize(path: &Path, page: u32, lines: &[LineBox]) -> Result<Option<Vec<PageTable>>, String> {
    if !linked() {
        return Ok(None);
    }
    let data = super::tools::ocr_tables(path, page)?;
    if data["tables_unavailable"] == true {
        return Ok(None);
    }
    Ok(Some(found(&data["pages"][0]["tables"], lines)))
}

struct Cell {
    /// 从 0 起，不含末尾
    rows: std::ops::Range<usize>,
    cols: std::ops::Range<usize>,
    /// 引擎交回的字（几行用换行隔开），和识别的行对照用
    raw: String,
    /// 写进表里的
    text: String,
    /// 有墨、没认出来的空格子：`text` 是占位的 `?`，不是印着的问号
    unread: bool,
    rect: Rect,
}

impl Cell {
    fn blank(&self) -> bool {
        self.text.is_empty() || self.unread
    }
}

/// 引擎交回的表格里认得好的那些，一行字只归一张表
pub fn found(tables: &Value, lines: &[LineBox]) -> Vec<PageTable> {
    let mut out: Vec<PageTable> = Vec::new();
    for t in tables.as_array().into_iter().flatten() {
        if let Some(mut table) = table_of(t, lines) {
            table.lines.retain(|l| !out.iter().any(|o| o.lines.contains(l)));
            if !table.lines.is_empty() {
                out.push(table);
            }
        }
    }
    out
}

fn rect_of(v: &Value) -> Option<Rect> {
    Some(Rect { x: v["x"].as_f64()?, y: v["y"].as_f64()?, width: v["width"].as_f64()?, height: v["height"].as_f64()? })
}

/// 这一行压着这一格：横着字的方向要压住一半（上下两行的格子只蹭到一点边，不算），顺着字的方向至少压住小半个字
fn over(line: &Rect, cell: &Rect, turned: bool) -> bool {
    let shared = |a: (f64, f64), b: (f64, f64)| a.1.min(b.1) - a.0.max(b.0);
    let ((along, across), (c_along, c_across)) = (spans(line, turned), spans(cell, turned));
    let height = across.1 - across.0;
    shared(across, c_across) >= height.min(c_across.1 - c_across.0) * 0.5 && shared(along, c_along) > height * 0.3
}

fn table_of(t: &Value, lines: &[LineBox]) -> Option<PageTable> {
    let size = |k: &str| t[k].as_u64().map(|n| n as usize);
    let (rows, cols, frame) = (size("rows")?, size("cols")?, rect_of(&t["bounds"])?);
    if rows < 2 || cols < 2 {
        return None;
    }
    let mut cells: Vec<Cell> = Vec::new();
    for c in t["cells"].as_array()? {
        let n = |k: &str| c[k].as_u64().map(|n| n as usize);
        let (row, col) = (n("row")?.checked_sub(1)?, n("col")?.checked_sub(1)?);
        let raw = c["text"].as_str().unwrap_or("").to_string();
        let mut text = clean(&crate::kb::pdf::join_lines(&raw.lines().collect::<Vec<_>>()));
        let unread = text.is_empty() && c["unread"] == true;
        if unread {
            text = "?".into();
        }
        cells.push(Cell { rows: row..(row + n("row_span").unwrap_or(1)).min(rows), cols: col..(col + n("col_span").unwrap_or(1)).min(cols), raw, text, unread, rect: rect_of(&c["bounds"])? });
    }
    let missed: Vec<String> = t["missed"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|m| !m.trim().is_empty()).map(String::from).collect();
    // 框里的行，字都在格子里的归这张表
    let inside = |r: &Rect| (frame.x..=frame.x + frame.width).contains(&(r.x + r.width / 2.0)) && (frame.y..=frame.y + frame.height).contains(&(r.y + r.height / 2.0));
    let mut words = Words::new(&cells, &missed, sideways(lines));
    let (mut held, mut cut, mut eaten) = (0, 0, Vec::new());
    for (i, l) in lines.iter().enumerate().filter(|(_, l)| inside(&l.rect)) {
        held += 1;
        if let Some(broken) = words.place(l) {
            eaten.push(i);
            cut += usize::from(broken);
        }
    }
    let blank = (0..cols).filter(|c| !cells.iter().any(|x| x.cols.contains(c) && !x.blank())).count();
    // 一成以上的行从词中间切断、四分之一以上的列全空、大半的行对不上：格子划错了
    let broken = cut >= 2 && cut * 10 >= held;
    if eaten.is_empty() || eaten.len() * 2 < held || broken || blank * 4 > cols {
        return None;
    }
    let parts = write(rows, cols, &cells, &missed);
    (!parts.is_empty()).then_some(PageTable { lines: eaten, parts })
}

// ---------- 一行字在不在格子里 ----------

/// 比字的一个单位：一个数（带正负号、括号、小数点、百分号，和它连着的字母、「万」「亿」）整个算一个，别的一个字一个
#[derive(Clone, Debug, PartialEq)]
struct Token {
    text: String,
    number: bool,
    /// 和前一个之间没有空白
    glued: bool,
}

impl Token {
    /// 两次识别常有出入的标点：格子里多出来不碍事
    fn soft(&self) -> bool {
        matches!(self.text.as_str(), "," | "." | ";" | ":" | "、" | "。" | "·" | "…" | "\"" | "'" | "“" | "”" | "‘" | "’" | "(" | ")" | "[" | "]" | "【" | "】" | "_" | "|")
    }
}

/// 全角的标点、数字、字母当半角，各种横线当减号
fn fold(c: char) -> char {
    match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        '−' | '–' | '—' | '―' | '﹣' => '-',
        c => c,
    }
}

fn numeral(c: char) -> bool {
    c.is_numeric() || "〇零一二三四五六七八九十百千万亿两壹贰叁肆伍陆柒捌玖拾佰仟".contains(c)
}

fn tokens(text: &str) -> Vec<Token> {
    let cs: Vec<char> = text.chars().map(fold).collect();
    let mut out: Vec<Token> = Vec::new();
    let (mut i, mut glued) = (0, false);
    while i < cs.len() {
        if cs[i].is_whitespace() {
            (i, glued) = (i + 1, false);
            continue;
        }
        // 括号里只有一个数：账上的负数，和不带括号的不是一个数
        let bracketed = (cs[i] == '(').then(|| number(&cs, nonblank(&cs, i + 1))).flatten().and_then(|(end, n)| {
            let close = nonblank(&cs, end);
            (cs.get(close) == Some(&')')).then(|| (close + 1, format!("({n})")))
        });
        let (end, text, number) = match bracketed.or_else(|| number(&cs, i)) {
            Some((end, n)) => {
                let (end, n) = units(&cs, end, n);
                (end, n, true)
            }
            None => (i + 1, cs[i].to_string(), false),
        };
        out.push(Token { text, number, glued });
        (i, glued) = (end, true);
    }
    out
}

fn nonblank(cs: &[char], mut at: usize) -> usize {
    while cs.get(at).is_some_and(|c| c.is_whitespace()) { at += 1; }
    at
}

// 只在数后收单位，不跨格。括号内外都可能有单位。
fn units(cs: &[char], mut at: usize, mut text: String) -> (usize, String) {
    loop {
        let k = nonblank(cs, at);
        let Some(&unit) = cs.get(k).filter(|c| "十百千万亿兆拾佰仟萬億%‰‱".contains(**c)) else { break };
        text.push(unit);
        at = k + 1;
    }
    (at, text)
}

/// 从 `i` 起是不是一个数：交回到哪为止和它的写法（千分位的逗号去掉）
fn number(cs: &[char], i: usize) -> Option<(usize, String)> {
    let digit = |k: usize| cs.get(k).is_some_and(char::is_ascii_digit);
    let mut at = i;
    let mut sign = String::new();
    // 「3-1」「A-1」里的横线不是负号
    if cs.get(i).is_some_and(|c| "-+±△▲<>≤≥≈~".contains(*c)) && !(i > 0 && cs[i - 1].is_ascii_alphanumeric()) {
        at = nonblank(cs, i + 1);
        if !cs.get(at).is_some_and(|c| numeral(*c) || (*c == '.' && digit(at + 1))) {
            return None;
        }
        sign.push(cs[i]);
    }
    let from = at;
    while let Some(&c) = cs.get(at) {
        let point = digit(at + 1) && ((c == ',' && at > from && digit(at - 1)) || (c == '.' && (at == from || digit(at - 1))));
        if !(numeral(c) || c.is_ascii_alphabetic() || point) {
            break;
        }
        at += 1;
    }
    let body: String = cs[from..at].iter().collect();
    if !body.chars().any(numeral) {
        return None;
    }
    let (whole, rest) = body.split_once('.').map_or((body.as_str(), None), |(w, r)| (w, Some(r)));
    let groups: Vec<&str> = whole.split(',').collect();
    let thousands = groups.len() > 1
        && groups.iter().enumerate().all(|(n, g)| g.chars().all(|c| c.is_ascii_digit()) && if n == 0 { (1..=3).contains(&g.len()) } else { g.len() == 3 })
        && rest.is_none_or(|r| !r.contains(','));
    let text = sign + &if thousands { body.replace(',', "") } else { body };
    Some(units(cs, at, text))
}

/// 一张表的字，记着哪些已经认给前面的行了
struct Words<'a> {
    cells: &'a [Cell],
    turned: bool,
    /// 每格的字，后面接着没放进格子的那几句
    pool: Vec<Vec<Token>>,
    used: Vec<Vec<bool>>,
}

impl<'a> Words<'a> {
    fn new(cells: &'a [Cell], missed: &[String], turned: bool) -> Words<'a> {
        let pool: Vec<Vec<Token>> = cells.iter().map(|c| c.raw.as_str()).chain(missed.iter().map(String::as_str)).map(tokens).collect();
        let used = pool.iter().map(|t| vec![false; t.len()]).collect();
        Words { cells, turned, pool, used }
    }

    /// 这一行的字是不是都在它压着的格子（和没放进格子的字）里，从左到右、一格里连着。都在：占掉那几个字，
    /// 交回有没有哪两格从一个词中间切开；不都在是 None
    fn place(&mut self, l: &LineBox) -> Option<bool> {
        let line = tokens(&l.text);
        let mut under: Vec<usize> = (0..self.cells.len()).filter(|&i| over(&l.rect, &self.cells[i].rect, self.turned)).collect();
        under.sort_by_key(|&i| (self.cells[i].cols.start, self.cells[i].rows.start));
        under.extend(self.cells.len()..self.pool.len());
        let found = self.seek(&line, 0, &under, &mut HashSet::new())?;
        let mut last = None;
        let mut broken = false;
        for (t, &(cell, at)) in line.iter().zip(&found) {
            broken |= t.glued && last.is_some_and(|c| c != cell);
            last = Some(cell);
            self.used[cell][at] = true;
        }
        Some(broken)
    }

    /// `line` 从第 `i` 个起，在 `under` 这几格里按顺序找：交回每个在哪一格的第几个。`dead` 是试过不行的
    fn seek(&self, line: &[Token], i: usize, under: &[usize], dead: &mut HashSet<(usize, usize)>) -> Option<Vec<(usize, usize)>> {
        if i == line.len() {
            return Some(Vec::new());
        }
        let (&cell, rest) = under.split_first()?;
        if dead.contains(&(i, under.len())) {
            return None;
        }
        let runs: Vec<Vec<usize>> = (0..self.pool[cell].len()).map(|from| self.run(&line[i..], cell, from)).collect();
        // 先试在这一格里连得最长的；一个都不在这格里也行
        for n in (0..=runs.iter().map(Vec::len).max().unwrap_or(0)).rev() {
            let run = runs.iter().find(|r| r.len() >= n).map_or(&[][..], |r| &r[..n]);
            if let Some(tail) = self.seek(line, i + n, rest, dead) {
                return Some(run.iter().map(|&at| (cell, at)).chain(tail).collect());
            }
        }
        dead.insert((i, under.len()));
        None
    }

    /// 从这一格的第 `from` 个起能连着对上几个。中间只许跳过不要紧的标点，两个数之间的不许
    fn run(&self, line: &[Token], cell: usize, from: usize) -> Vec<usize> {
        let (have, used) = (&self.pool[cell], &self.used[cell]);
        let mut out: Vec<usize> = Vec::new();
        let mut at = from;
        for t in line {
            if let Some(&last) = out.last() {
                at = last + 1;
                while have.get(at).is_some_and(|h| h.text != t.text && h.soft()) && !(have[last].number && t.number) {
                    at += 1;
                }
            }
            if !have.get(at).is_some_and(|h| h.text == t.text) || used[at] {
                break;
            }
            out.push(at);
        }
        out
    }
}

/// 写成 Markdown 表，第一行当表头；太大的按行切开，每段的框是它那几行的
fn write(rows: usize, cols: usize, cells: &[Cell], missed: &[String]) -> Vec<LineBox> {
    let mut grid: Vec<Vec<Option<&Cell>>> = vec![vec![None; cols]; rows];
    for c in cells {
        let whole = c.cols.len() == cols;
        for r in c.rows.clone() {
            for k in c.cols.clone().take(if whole { 1 } else { cols }) {
                grid[r][k] = Some(c);
            }
        }
    }
    let said = |c: &Option<&Cell>| c.is_some_and(|c| !c.blank());
    let shown: Vec<usize> = (0..cols).filter(|&k| grid.iter().any(|r| said(&r[k]))).collect();
    let line = |r: usize| format!("| {} |", shown.iter().map(|&k| grid[r][k].map_or("", |c| c.text.as_str())).collect::<Vec<_>>().join(" | "));
    let mut full = (0..rows).filter(|&r| grid[r].iter().any(said));
    let Some(head) = full.next() else { return Vec::new() };
    let mut groups: Vec<(Vec<usize>, usize)> = Vec::new();
    for r in full {
        let n = line(r).chars().count();
        match groups.last_mut() {
            Some((g, chars)) if g.len() < BLOCK_ROWS && *chars + n <= BLOCK_CHARS => {
                g.push(r);
                *chars += n;
            }
            _ => groups.push((vec![r], n)),
        }
    }
    let count = groups.len();
    groups
        .into_iter()
        .enumerate()
        .map(|(i, (g, _))| {
            let mut text = format!("{}\n|{}", line(head), " --- |".repeat(shown.len()));
            for &r in &g {
                text.push('\n');
                text.push_str(&line(r));
            }
            if i + 1 == count && !missed.is_empty() {
                text.push_str(&format!("\n没放进格子的字：{}", missed.iter().map(|m| clean(m)).collect::<Vec<_>>().join("；")));
            }
            // 第一段连表头一起框
            let boxes = cells.iter().filter(|c| c.rows.clone().any(|r| g.contains(&r) || (i == 0 && r == head))).map(|c| c.rect);
            LineBox { text, rect: boxes.reduce(around).unwrap_or(Rect { x: 0.0, y: 0.0, width: 0.0, height: 0.0 }) }
        })
        .collect()
}

fn around(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect { x, y, width: (a.x + a.width).max(b.x + b.width) - x, height: (a.y + a.height).max(b.y + b.height) - y }
}

/// 一页的字，进了表格的行换成 Markdown 表（放在它第一行原来的地方）。`text` 是这些行按顺序拼的
pub fn compose(text: &str, lines: &[LineBox], tables: &[PageTable]) -> String {
    if tables.is_empty() {
        return text.to_string();
    }
    let mut out = String::new();
    let mut at = 0;
    for (i, l) in lines.iter().enumerate() {
        // 行在整页的字里依次出现，之间是换行或空一行
        let line = l.text.trim();
        let gap = match text[at..].find(line) {
            Some(n) => {
                let gap = if text[at..at + n].contains("\n\n") { "\n\n" } else { "\n" };
                at += n + line.len();
                gap
            }
            None => "\n",
        };
        if let Some(t) = tables.iter().find(|t| t.lines.contains(&i)) {
            if t.lines[0] == i {
                for p in &t.parts {
                    out.push_str("\n\n");
                    out.push_str(&p.text);
                }
                out.push_str("\n\n");
            }
            continue;
        }
        out.push_str(gap);
        out.push_str(line);
    }
    super::tidy(&out)
}

#[cfg(test)]
pub(crate) mod tests {
    use serde_json::json;

    use super::*;

    /// 一行：字、左边、离页底多高、多宽
    pub fn line(text: &str, x: f64, y: f64, width: f64) -> LineBox {
        LineBox { text: text.into(), rect: Rect { x, y, width, height: 10.0 } }
    }

    /// 引擎交回的一张表：每列 100 宽、每行 20 高，左上角在 (50, top)。格子可以写成「字>2」（横跨两列）
    pub fn engine_table(top: f64, rows: &[&[&str]]) -> Value {
        let cols = rows.iter().map(|r| r.len()).max().unwrap();
        let mut cells = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            for (c, text) in row.iter().enumerate() {
                let (text, span) = text.rsplit_once('>').map_or((*text, 1), |(t, n)| (t, n.parse().unwrap()));
                let mut cell = json!({ "row": r + 1, "col": c + 1, "text": text, "bounds": { "x": 50.0 + c as f64 * 100.0, "y": top - (r + 1) as f64 * 20.0, "width": 100.0 * span as f64, "height": 20.0 } });
                if span > 1 {
                    cell["col_span"] = json!(span);
                }
                cells.push(cell);
            }
        }
        json!({ "n": 1, "rows": rows.len(), "cols": cols, "bounds": { "x": 50.0, "y": top - rows.len() as f64 * 20.0, "width": cols as f64 * 100.0, "height": rows.len() as f64 * 20.0 }, "cells": cells, "missed": [] })
    }

    /// 上面那张表每格各识别成一行
    pub fn cell_lines(top: f64, rows: &[&[&str]]) -> Vec<LineBox> {
        rows.iter().enumerate().flat_map(|(r, row)| row.iter().enumerate().filter(|(_, t)| !t.is_empty()).map(move |(c, t)| line(t, 55.0 + c as f64 * 100.0, top - r as f64 * 20.0 - 15.0, 60.0))).collect()
    }

    const LEDGER: &[&[&str]] = &[&["项目", "本期", "上期"], &["现金流入", "1 200", "980"], &["现金流出", "", "760"]];

    fn prose(top: f64, n: usize) -> Vec<LineBox> {
        (0..n).map(|i| line("这一行是正文，从左边一直写到右边，占满整个版心的宽度。", 50.0, top - i as f64 * 20.0, 300.0)).collect()
    }

    #[test]
    fn pages_that_look_tabular() {
        assert!(tabular(&[prose(700.0, 5), cell_lines(500.0, LEDGER)].concat()), "三列的账");
        // 两列，一列只有「是 / 否」
        let checks: Vec<LineBox> = (0..4).flat_map(|i| [line("你是否看得懂这家公司的业务？", 50.0, 500.0 - i as f64 * 20.0, 200.0), line("是 否", 300.0, 500.0 - i as f64 * 20.0, 40.0)]).collect();
        assert!(tabular(&checks));
        // 扫歪 90 度的同一页
        let turned: Vec<LineBox> = checks.iter().map(|l| LineBox { text: l.text.clone(), rect: Rect { x: l.rect.y, y: l.rect.x, width: l.rect.height, height: l.rect.width } }).collect();
        assert!(tabular(&turned));
    }

    #[test]
    fn prose_and_two_columns_do_not_look_tabular() {
        assert!(!tabular(&[]));
        assert!(!tabular(&prose(700.0, 20)));
        // 两栏：每排两段，都长；三段的末行短
        let columns: Vec<LineBox> = (0..20)
            .flat_map(|i| {
                let y = 700.0 - i as f64 * 15.0;
                [line("The left column runs on and on here", 50.0, y, if i % 7 == 6 { 60.0 } else { 220.0 }), line("and the right column does the same thing", 300.0, y, 220.0)]
            })
            .collect();
        assert!(!tabular(&columns));
        // 正文里只有一排带页码
        assert!(!tabular(&[prose(700.0, 10), vec![line("第三章", 50.0, 40.0, 40.0), line("27", 330.0, 40.0, 15.0)]].concat()));
    }

    #[test]
    fn a_table_is_written_as_markdown_and_takes_its_lines() {
        let lines = [prose(700.0, 2), cell_lines(500.0, LEDGER), prose(400.0, 1)].concat();
        let got = found(&json!([engine_table(500.0, LEDGER)]), &lines);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].lines, (2..10).collect::<Vec<_>>(), "表里的八格都进了表，正文没有");
        assert_eq!(got[0].parts.len(), 1);
        assert_eq!(got[0].parts[0].text, "| 项目 | 本期 | 上期 |\n| --- | --- | --- |\n| 现金流入 | 1 200 | 980 |\n| 现金流出 |  | 760 |");
        assert!(is_table(&got[0].parts[0].text) && !is_table(&lines[0].text));
        assert_eq!(got[0].parts[0].rect, Rect { x: 50.0, y: 440.0, width: 300.0, height: 60.0 }, "框是整张表");
        let text = compose(&lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n"), &lines, &got);
        assert_eq!(text.matches("现金流入").count(), 1, "表里的字不重复：{text}");
        assert!(text.find("| 项目").unwrap() > text.find("这一行是正文").unwrap() && text.trim_end().ends_with("宽度。"), "在原来的位置：{text}");
        assert_eq!(compose("原样\n的字", &lines, &[]), "原样\n的字");
    }

    #[test]
    fn a_line_the_cells_do_not_hold_stays_in_the_text() {
        // 引擎的格子里少认了一个字、一整格没认出：那两行留在正文，别的进表
        let mut lines = cell_lines(500.0, LEDGER);
        lines[3].text = "现金净流入".into();
        let mut t = engine_table(500.0, LEDGER);
        t["cells"][7]["unread"] = json!(true);
        let got = found(&json!([t]), &lines);
        assert_eq!(got[0].lines, [0, 1, 2, 4, 5, 6, 7]);
        assert!(got[0].parts[0].text.ends_with("| 现金流出 | ? | 760 |"), "{}", got[0].parts[0].text);
        assert!(compose("", &lines, &got).contains("现金净流入"));
        // 一行跨几格、中间有空格：也算进表里
        let row = [line("项目 本期 上期", 55.0, 485.0, 280.0), line("现金流入 1 200 980", 55.0, 465.0, 280.0), line("现金流出", 55.0, 445.0, 60.0), line("760", 255.0, 445.0, 30.0)];
        assert_eq!(found(&json!([engine_table(500.0, LEDGER)]), &row)[0].lines, [0, 1, 2, 3]);
    }

    #[test]
    fn a_number_goes_into_the_table_only_whole() {
        let one = |line_says: &str, cell_says: &str| {
            let rows: &[&[&str]] = &[&["项目", "本期"], &["现金", cell_says], &["存款", "7"]];
            let mut lines = cell_lines(500.0, rows);
            lines[3].text = line_says.into();
            let got = found(&json!([engine_table(500.0, rows)]), &lines).remove(0);
            let text = compose("", &lines, std::slice::from_ref(&got));
            assert!(got.lines.contains(&3) || text.lines().any(|l| l == line_says), "没进表就还在正文里：{text}");
            got.lines.contains(&3)
        };
        // 同一个数的不同写法
        for (l, c) in [("1200", "1,200"), ("1,200.50", "1200.50"), ("１，２００", "1,200"), ("−35", "-35"), ("12%", "12 %"), ("(1,200)", "（1200）"), ("1 200", "1 200"), ("1200万", "1200 万"), ("-1200", "− 1200"), ("(1200)", "（ 1,200 ）"), ("12‰", "12 ‰")] {
            assert!(one(l, c), "{l} / {c}");
        }
        // 不是同一个数：少一位、多一位、差小数点、差正负号、差单位、把两个数连成一个
        for (l, c) in [("1200", "12,000"), ("1200", "120"), ("1200", "11200"), ("1200", "1200万"), ("1.200", "1,200"), ("12.5", "125"), ("1200", "-1200"), ("1,200", "(1,200)"), ("12", "12%"), ("二百", "一千二百"), ("1 200", "1200"), ("1200", "1 200"), ("5 200", "5 1 200"), ("5", ".5")] {
            assert!(!one(l, c), "{l} / {c}");
        }
        for changed in ["- 1200", "+ 1200", "( 1200 )", "1200 万", "1200 亿", "1200 千", "1200 %", "1200 ‰"] {
            assert!(!one("1200", changed) && !one(changed, "1200"), "{changed}");
        }
        let rows: &[&[&str]] = &[&["项目", "金额（万元）"], &["现金", "-"], &["存款", "1200"]];
        let lines = cell_lines(500.0, rows);
        assert_eq!(found(&json!([engine_table(500.0, rows)]), &lines)[0].lines.len(), lines.len());
        // 编号里的横线不是负号
        assert!(one("表3-1", "表3-1") && one("3-1", "3—1") && !one("3-1", "31"));
    }

    #[test]
    fn words_match_only_when_they_run_on_in_the_cell() {
        let one = |line_says: &str, cell_says: &str| {
            let rows: &[&[&str]] = &[&["项目", "本期"], &[cell_says, "5"], &["存款", "7"]];
            let mut lines = cell_lines(500.0, rows);
            lines[2].text = line_says.into();
            found(&json!([engine_table(500.0, rows)]), &lines)[0].lines.contains(&2)
        };
        assert!(one("销售商品提供劳务", "销售商品、提供劳务"), "两次识别差一个标点");
        assert!(one("到的现金", "销售商品收\n到的现金"), "一格里的后一行");
        assert!(!one("已付款项", "已未付款项"), "不跳字");
    }

    #[test]
    fn the_same_words_are_taken_once() {
        // 两行一样的数，合并的格子里只认出一次：第二行留在正文
        let rows: &[&[&str]] = &[&["项目", "本期"], &["现金\n存款", "500"]];
        let mut lines = cell_lines(500.0, &[&["项目", "本期"]]);
        lines.extend([line("现金", 55.0, 471.0, 60.0), line("500", 155.0, 471.0, 60.0), line("存款", 55.0, 461.0, 60.0), line("500", 155.0, 461.0, 60.0)]);
        let got = found(&json!([engine_table(500.0, rows)]), &lines);
        assert_eq!(got[0].lines, [0, 1, 2, 3, 4]);
        assert_eq!(compose("", &lines, &got).matches("500").count(), 2);
        // 认出两次就都进表
        let rows: &[&[&str]] = &[&["项目", "本期"], &["现金\n存款", "500\n500"]];
        assert_eq!(found(&json!([engine_table(500.0, rows)]), &lines)[0].lines, [0, 1, 2, 3, 4, 5]);
        // 上一行的格子里有这个数、自己那格认成了别的：行框蹭到上面的格子也不算
        let rows: &[&[&str]] = &[&["项目", "本期"], &["现金", "1200"], &["存款", "12000"]];
        let mut lines = cell_lines(500.0, &[&["项目", "本期"], &["现金", ""], &["存款", "1200"]]);
        lines[4].rect.y += 7.0;
        assert_eq!(found(&json!([engine_table(500.0, rows)]), &lines)[0].lines, [0, 1, 2, 3]);
    }

    #[test]
    fn a_printed_question_mark_is_not_an_empty_cell() {
        // 一整行、一整列只有问号：是字，照写
        let rows: &[&[&str]] = &[&["国家", "产量", "?"], &["甲国", "12", "?"], &["?", "?", "?"]];
        let lines = cell_lines(500.0, rows);
        let got = found(&json!([engine_table(500.0, rows)]), &lines);
        assert_eq!(got[0].lines.len(), 9);
        assert_eq!(got[0].parts[0].text, "| 国家 | 产量 | ? |\n| --- | --- | --- |\n| 甲国 | 12 | ? |\n| ? | ? | ? |");
        // 有墨没认出来的占位照旧当空的：整行、整列都是就不写
        let rows: &[&[&str]] = &[&["国家", "产量", "人口", ""], &["甲国", "12", "3", ""], &["", "", "", ""]];
        let mut t = engine_table(500.0, rows);
        for i in [3, 7, 8, 9, 10, 11] {
            t["cells"][i]["unread"] = json!(true);
        }
        let got = found(&json!([t]), &cell_lines(500.0, rows));
        assert_eq!(got[0].parts[0].text, "| 国家 | 产量 | 人口 |\n| --- | --- | --- |\n| 甲国 | 12 | 3 |");
    }

    #[test]
    fn wrapped_cells_join_like_the_body() {
        let rows: &[&[&str]] = &[&["项目", "附注|页"], &["销售商品收\n到的现金", "The bal-\nance due"], &["", ""]];
        let lines = [cell_lines(500.0, &[&["项目", "附注|页"]]), vec![line("销售商品收", 55.0, 471.0, 60.0), line("到的现金", 55.0, 461.0, 60.0), line("The bal-", 155.0, 471.0, 60.0), line("ance due", 155.0, 461.0, 60.0)]].concat();
        let mut t = engine_table(500.0, rows);
        // 底纹让有字的格子也算「有墨没认出」；只有 `?` 的行不写
        t["cells"][0]["unread"] = json!(true);
        t["cells"][4]["unread"] = json!(true);
        let got = found(&json!([t]), &lines);
        assert_eq!(got[0].parts[0].text, "| 项目 | 附注｜页 |\n| --- | --- |\n| 销售商品收到的现金 | The balance due |");
        assert_eq!(got[0].lines, (0..6).collect::<Vec<_>>(), "断行的、带竖线的都对得上");
    }

    #[test]
    fn badly_cut_grids_are_refused() {
        // 名单被硬切成两列，词从中间断开
        let rows: &[&[&str]] = &[&["生物医", "学工程"], &["材料科", "学工程"], &["计算机", "科学"], &["运筹", "学"]];
        let lines: Vec<LineBox> = rows.iter().enumerate().map(|(r, row)| line(&row.concat(), 60.0, 485.0 - r as f64 * 20.0, 180.0)).collect();
        assert!(found(&json!([engine_table(500.0, rows)]), &lines).is_empty());
        // 好几列全空
        let gaps: &[&[&str]] = &[&["地址", "", "", "", "北京"], &["邮编", "", "", "", "100038"]];
        assert!(found(&json!([engine_table(500.0, gaps)]), &cell_lines(500.0, gaps)).is_empty());
        // 只有一列、框里大半的行对不上
        let one: &[&[&str]] = &[&["甲"], &["乙"]];
        assert!(found(&json!([engine_table(500.0, one)]), &cell_lines(500.0, one)).is_empty());
        assert!(found(&json!([engine_table(500.0, LEDGER)]), &cell_lines(500.0, &[&["别的", "几个", "字"], &["都", "不在", "里面"]])).is_empty());
        assert!(found(&json!(null), &lines).is_empty());
    }

    #[test]
    fn merged_cells_and_long_tables() {
        let rows: &[&[&str]] = &[&["种类", "资产>2"], &["现金", "1", "2"], &["一、合计>3"]];
        let got = found(&json!([engine_table(500.0, rows)]), &cell_lines(500.0, &[&["种类", "资产"], &["现金", "1", "2"], &["一、合计"]]));
        assert_eq!(got[0].parts[0].text, "| 种类 | 资产 | 资产 |\n| --- | --- | --- |\n| 现金 | 1 | 2 |\n| 一、合计 |  |  |", "横跨整行的只写一次");
        // 90 行：每段最多 40 行，都带表头，框各是各的
        let names: Vec<[String; 2]> = (0..90).map(|i| if i == 0 { ["年份".to_string(), "数".to_string()] } else { [format!("{}", 1900 + i), format!("{i}")] }).collect();
        let rows: Vec<Vec<&str>> = names.iter().map(|r| r.iter().map(String::as_str).collect()).collect();
        let rows: Vec<&[&str]> = rows.iter().map(Vec::as_slice).collect();
        let got = found(&json!([engine_table(2000.0, &rows)]), &cell_lines(2000.0, &rows));
        let parts = &got[0].parts;
        assert!(parts.len() >= 3 && parts.iter().all(|p| p.text.starts_with("| 年份 | 数 |\n| --- | --- |\n") && p.text.lines().count() <= BLOCK_ROWS + 2));
        assert_eq!(parts.iter().map(|p| p.text.lines().count() - 2).sum::<usize>(), 89, "一行不少");
        assert!(parts.windows(2).all(|w| w[1].rect.y + w[1].rect.height <= w[0].rect.y + 0.01), "从上到下，互不重叠");
    }
}
