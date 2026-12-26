//! 整库导出与恢复。
//!
//! 导出 = 一个文件夹：`library.json`（全部表、逐行，格式版本 3；更早的版本不再收），
//! `files/`（库里记着的 Studio 里的原件：`Library/` 的文献原件、`Sources/` 的网页和本机文件连同它们的图，照相对 Studio 的路径放，
//! APFS 上是克隆）和 `files.json`（相对路径、SHA-256、大小），`skills/<名字>/SKILL.md`（站主的技能，Studio 的 `Skills/`），`README.txt`。
//!
//! 恢复时 `files/` 里的放回 Studio：那里没有的放回去，有且内容相同的跳过，有但内容不同的不覆盖、记进结果。
//!
//! `library.json` 是通用的表转储：所有表、所有列，以后 migration 新加的列自动包括；每张表记下行数与摘要（SHA-256）。
//! 导出写完马上自检：按导出重建一个临时库，逐表核对，全部文件重算哈希，都对才算导出成功。
//!
//! 恢复（备份或导出）都先在临时库里准备好：检查 → （导出：按导出时的版本建表、写入、逐表核对）→ 升到最新版本；
//! 然后在主库的锁里：「恢复前」备份 → 整库复制进主库（一步完成）→ 重建搜索索引。主库打不开时也能恢复。

use crate::backup;
use crate::common::{err, new_uid};
use crate::db;
use crate::import::Check;
use crate::{metadata, pith_tools::remote::AUTH};
use crate::studio::Studio;
use rusqlite::Connection;
use rusqlite::types::{Value, ValueRef};
use serde::{Deserialize, Serialize};
use serde_json::Value as J;
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// 导出格式的标识：定下就不改，不跟着 App 改名（`docs/decisions/data.md`）
pub const FORMAT: &str = "research-lab-library";
/// 3：3.0.0 的导出（原件都在 `files/`，技能平铺）。版本 1 是清库以前的，版本 2 还带着数据目录里的 `data/`，恢复时都拒绝（`read_envelope`）
pub const FORMAT_VERSION: i64 = 3;
pub const JSON_NAME: &str = "library.json";
/// 导出里放 Studio 原件的文件夹（里面照相对 Studio 的路径）
pub const FILES_DIR: &str = "files";
/// 原件的清单
pub const FILES_JSON: &str = "files.json";

/// 界面上的中文名，也是核对表的顺序；不认识的表（以后的 migration）排在后面，用表名
const LABELS: &[(&str, &str)] = &[
    ("items", "文献"),
    ("item_fields", "文献字段"),
    ("creators", "作者"),
    ("item_relations", "文献关联"),
    ("collections", "集合"),
    ("collection_items", "集合里的文献"),
    ("collection_attachments", "集合里的附件"),
    ("collection_notes", "集合里的笔记"),
    ("tags", "标签"),
    ("item_tags", "文献的标签"),
    ("attachment_tags", "附件的标签"),
    ("note_tags", "笔记的标签"),
    ("annotation_tags", "标注的标签"),
    ("attachments", "附件"),
    ("files", "附件文件记录"),
    ("notes", "笔记"),
    ("annotations", "标注"),
    ("reader_states", "阅读位置"),
    ("local_reader_states", "本机 PDF 阅读位置"),
    ("signatures", "签名"),
    ("metadata_lookups", "联网补全记录"),
    ("item_openalex", "OpenAlex 记录"),
    ("duplicate_dismissals", "「不是重复」"),
    ("import_runs", "导入记录"),
    ("settings", "设置"),
    ("tool_access", "Pith 工具开关"),
    ("tool_calls", "Pith 工具调用次数"),
    ("tool_clients", "Pith 工具客户端"),
    ("concept_texts", "书的文本"),
    ("concept_units", "文本的单元"),
    ("concept_paragraphs", "文本的段落"),
    ("concept_alignments", "中英对齐"),
    ("concept_aligned_pairs", "对齐的段落"),
    ("conversations", "对话"),
    ("messages", "对话的消息"),
    ("knowledge_bases", "原文层"),
    ("kb_materials", "原文的材料"),
    ("passages", "材料的段落块"),
    ("web_pages", "对话里取回的网页"),
    ("web_blocks", "网页的块"),
    ("web_images", "网页里的图"),
    ("kb_files", "原文里的本机文件"),
    ("kb_images", "原文里的图"),
    ("projects", "项目"),
    ("project_folders", "项目挂的文件夹"),
    ("chat_asks", "等着的 ASK 卡"),
    ("prompts", "提示词"),
    ("chat_evidence", "对话的证据账"),
    ("chat_summaries", "对话的压缩摘要"),
    ("field_sources", "字段的来源"),
    ("library_watch", "盯着的文件夹"),
];

/// 不进整库导出的表（过程数据）：入库的队列（2.0.0 第 17 期）、本机 MCP 记下的撤销步（3.4.0）。恢复以后它们是空的
const NOT_EXPORTED: &[&str] = &["import_queue", "library_steps"];

fn label(table: &str) -> String {
    LABELS.iter().find(|(t, _)| *t == table).map_or_else(|| table.to_string(), |(_, l)| l.to_string())
}

fn order(table: &str) -> usize {
    LABELS.iter().position(|(t, _)| *t == table).unwrap_or(LABELS.len())
}

// ---------------- 通用的表转储 ----------------

/// 一张表：列（按表结构的顺序）与每行的规范化 JSON（`{"列":值,…}`，列序固定）。
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<String>,
}

impl Table {
    /// 摘要：行排序后逐行 SHA-256，与行的先后无关
    pub fn digest(&self) -> Digest {
        let mut sorted: Vec<&String> = self.rows.iter().collect();
        sorted.sort();
        let mut h = Sha256::new();
        for r in sorted {
            h.update(r.as_bytes());
            h.update(b"\n");
        }
        Digest { rows: self.rows.len(), sha256: zotero_import::util::hex(&h.finalize()) }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Digest {
    pub rows: usize,
    pub sha256: String,
}

pub fn table_names(c: &Connection) -> Result<Vec<String>, String> {
    let mut st = c.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name").map_err(err)?;
    let all: Vec<String> = st.query_map([], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    Ok(all.into_iter().filter(|t| !NOT_EXPORTED.contains(&t.as_str())).collect())
}

pub fn columns(c: &Connection, table: &str) -> Result<Vec<String>, String> {
    let mut st = c.prepare("SELECT name FROM pragma_table_info(?1) ORDER BY cid").map_err(err)?;
    st.query_map([table], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn cell(table: &str, col: &str, v: ValueRef) -> Result<String, String> {
    Ok(match v {
        ValueRef::Null => "null".into(),
        ValueRef::Integer(i) => i.to_string(),
        ValueRef::Real(f) if f.is_finite() => serde_json::to_string(&f).map_err(err)?,
        ValueRef::Real(_) => return Err(format!("{table}.{col} 里有不是有限数的值，导不出来")),
        ValueRef::Text(t) => serde_json::to_string(std::str::from_utf8(t).map_err(|_| format!("{table}.{col} 里有不是 UTF-8 的文字"))?).map_err(err)?,
        ValueRef::Blob(_) => return Err(format!("{table}.{col} 是二进制数据，导出格式不支持")),
    })
}

fn line(columns: &[String], cells: &[String]) -> String {
    let mut s = String::from("{");
    for (i, (k, v)) in columns.iter().zip(cells).enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&serde_json::to_string(k).unwrap_or_default());
        s.push(':');
        s.push_str(v);
    }
    s.push('}');
    s
}

/// 读出一张表的全部行（只取 `columns` 这几列；按 rowid，与写入的先后一致）。
pub fn dump_table(c: &Connection, table: &str, columns: &[String]) -> Result<Table, String> {
    let cols = columns.iter().map(|c| quote(c)).collect::<Vec<_>>().join(", ");
    let mut st = c.prepare(&format!("SELECT {cols} FROM {} ORDER BY rowid", quote(table))).map_err(err)?;
    let mut rows = Vec::new();
    let mut q = st.query([]).map_err(err)?;
    while let Some(r) = q.next().map_err(err)? {
        let cells = (0..columns.len()).map(|i| cell(table, &columns[i], r.get_ref(i).map_err(err)?)).collect::<Result<Vec<_>, _>>()?;
        rows.push(line(columns, &cells));
    }
    Ok(Table { columns: columns.to_vec(), rows })
}

/// 整个库：表名 → 表
pub fn dump(c: &Connection) -> Result<BTreeMap<String, Table>, String> {
    let mut out = BTreeMap::new();
    for t in table_names(c)? {
        let cols = columns(c, &t)?;
        out.insert(t.clone(), dump_table(c, &t, &cols)?);
    }
    Ok(out)
}

fn json_cell(table: &str, col: &str, v: &J) -> Result<(String, Value), String> {
    Ok(match v {
        J::Null => ("null".into(), Value::Null),
        J::Number(n) if n.is_i64() => {
            let i = n.as_i64().unwrap_or_default();
            (i.to_string(), Value::Integer(i))
        }
        J::Number(n) => {
            let f = n.as_f64().filter(|f| f.is_finite()).ok_or_else(|| format!("{table}.{col} 的数字超出范围"))?;
            (serde_json::to_string(&f).map_err(err)?, Value::Real(f))
        }
        J::String(s) => (serde_json::to_string(s).map_err(err)?, Value::Text(s.clone())),
        _ => return Err(format!("{table}.{col} 的值不是文字、数字或空")),
    })
}

/// 导出里的一行 → 规范化 JSON 行 + 要写入的值。`strict`：行里不能有表里没有的列、也不能缺列。
fn parse_row(table: &str, columns: &[String], row: &serde_json::Map<String, J>, strict: bool) -> Result<(String, Vec<Value>), String> {
    if strict && let Some(k) = row.keys().find(|k| !columns.contains(k)) {
        return Err(format!("{table} 里有这个版本没有的列 {k}"));
    }
    let mut cells = Vec::with_capacity(columns.len());
    let mut values = Vec::with_capacity(columns.len());
    for col in columns {
        let v = match row.get(col) {
            Some(v) => v,
            None if strict => return Err(format!("{table} 的一行缺少列 {col}")),
            None => &J::Null,
        };
        let (c, v) = json_cell(table, col, v)?;
        cells.push(c);
        values.push(v);
    }
    Ok((line(columns, &cells), values))
}

/// 把行写进（空的）库：一个事务，期间关掉外键检查，写完再整体查一遍外键。返回各表的规范化行（用于核对）。
pub fn load(c: &mut Connection, tables: &BTreeMap<String, Vec<serde_json::Map<String, J>>>, strict: bool) -> Result<BTreeMap<String, Table>, String> {
    let have: HashSet<String> = table_names(c)?.into_iter().collect();
    if strict && let Some(t) = tables.keys().find(|t| !have.contains(*t)) {
        return Err(format!("导出里有这个版本没有的表 {t}"));
    }
    if strict && let Some(t) = have.iter().find(|t| !tables.contains_key(*t)) {
        return Err(format!("导出不完整：缺少「{}」", label(t)));
    }
    c.execute_batch("PRAGMA foreign_keys = OFF").map_err(err)?;
    let result = (|| {
        let tx = c.transaction().map_err(err)?;
        let mut out = BTreeMap::new();
        for (t, rows) in tables.iter().filter(|(t, _)| have.contains(*t)) {
            let cols = columns(&tx, t)?;
            let sql = format!(
                "INSERT INTO {} ({}) VALUES ({})",
                quote(t),
                cols.iter().map(|c| quote(c)).collect::<Vec<_>>().join(", "),
                (1..=cols.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", ")
            );
            let mut st = tx.prepare(&sql).map_err(err)?;
            let mut lines = Vec::with_capacity(rows.len());
            for (i, row) in rows.iter().enumerate() {
                let (l, values) = parse_row(t, &cols, row, strict)?;
                st.execute(rusqlite::params_from_iter(values)).map_err(|e| format!("写入{}第 {} 行失败：{e}", label(t), i + 1))?;
                lines.push(l);
            }
            out.insert(t.clone(), Table { columns: cols, rows: lines });
        }
        let broken: i64 = tx.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0)).map_err(err)?;
        if broken > 0 {
            return Err(format!("有 {broken} 处引用对不上（比如附件指向不存在的文献）"));
        }
        tx.commit().map_err(err)?;
        Ok(out)
    })();
    c.execute_batch("PRAGMA foreign_keys = ON").map_err(err)?;
    result
}

/// 逐表核对：`expected`（来源）↔ `actual`（库里）。不一致时列出最多 5 行的开头。
pub fn compare(expected: &BTreeMap<String, Digest>, actual: &BTreeMap<String, Table>) -> Vec<Check> {
    let mut names: Vec<&String> = expected.keys().chain(actual.keys()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    names.sort_by_key(|n| (order(n), n.to_string()));
    names
        .into_iter()
        .map(|t| {
            let want = expected.get(t);
            let got = actual.get(t).map(Table::digest);
            let ok = want.is_some() && want == got.as_ref();
            Check {
                category: t.clone(),
                label: label(t),
                source: want.map_or(0, |d| d.rows),
                stored: got.as_ref().map_or(0, |d| d.rows),
                ok,
                diff: if ok { vec![] } else { vec![format!("{}：行数或内容对不上", label(t))] },
            }
        })
        .collect()
}

// ---------------- 数量 ----------------

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub items: usize,
    pub attachments: usize,
    pub notes: usize,
    pub annotations: usize,
    pub collections: usize,
    pub tags: usize,
    /// 附件文件（文件库里的）个数与总大小
    pub files: usize,
    pub bytes: u64,
}

fn counts(rows: impl Fn(&str) -> usize, bytes: u64) -> Counts {
    Counts {
        items: rows("items"),
        attachments: rows("attachments"),
        notes: rows("notes"),
        annotations: rows("annotations"),
        collections: rows("collections"),
        tags: rows("tags"),
        files: rows("files"),
        bytes,
    }
}

fn library_counts(c: &Connection) -> Result<Counts, String> {
    let n = |t: &str| c.query_row(&format!("SELECT COUNT(*) FROM {}", quote(t)), [], |r| r.get::<_, i64>(0)).unwrap_or(0) as usize;
    let bytes: i64 = c.query_row("SELECT COALESCE(SUM(size), 0) FROM files", [], |r| r.get(0)).map_err(err)?;
    Ok(counts(n, bytes as u64))
}

/// Studio 里的一份原件：相对 Studio 的路径、SHA-256、大小
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudioFile {
    pub path: String,
    pub sha256: String,
    pub size: u64,
}

/// 库里记着的 Studio 原件：附件的文件（`attachments.path`），和 Zotero 网页快照旁边的资源文件（相对主文件所在的文件夹）
fn recorded_files(rows: impl Iterator<Item = (Option<String>, Option<String>, Option<String>)>, size_of: impl Fn(&str) -> Option<u64>) -> Vec<StudioFile> {
    let mut out: Vec<StudioFile> = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |path: String, sha: String| {
        if let Some(size) = size_of(&sha)
            && seen.insert(path.clone())
        {
            out.push(StudioFile { path, sha256: sha, size });
        }
    };
    for (path, sha, meta) in rows {
        let (Some(path), Some(sha)) = (path, sha) else { continue };
        let dir = path.rsplit_once('/').map(|(d, _)| d.to_string());
        push(path, sha);
        let extras = meta.and_then(|m| serde_json::from_str::<J>(&m).ok()).and_then(|m| m.get("extraFiles").and_then(J::as_array).cloned()).unwrap_or_default();
        for e in extras {
            if let (Some(dir), Some(rel), Some(sha)) = (&dir, e.get(0).and_then(J::as_str), e.get(1).and_then(J::as_str)) {
                push(format!("{dir}/{rel}"), sha.to_string());
            }
        }
    }
    out
}

/// `Sources/` 里库里记着的原件（相对 Studio 的路径、SHA-256、大小），同一个路径只算一次
const SOURCES_SQL: [&str; 4] = [
    "SELECT path, sha256, size FROM web_pages WHERE path IS NOT NULL ORDER BY id",
    "SELECT path, sha256, size FROM web_images WHERE path IS NOT NULL ORDER BY id",
    "SELECT copy_path, sha256, bytes FROM kb_files WHERE copy_path IS NOT NULL ORDER BY id",
    "SELECT path, sha256, size FROM kb_images WHERE path IS NOT NULL ORDER BY id",
];

fn source_files(rows: impl Iterator<Item = (Option<String>, Option<String>, Option<i64>)>, seen: &mut HashSet<String>) -> Vec<StudioFile> {
    rows.filter_map(|(p, s, n)| Some((p?, s?, n?)))
        .filter(|(p, s, n)| *n >= 0 && s.len() == 64 && seen.insert(p.clone()))
        .map(|(path, sha256, size)| StudioFile { path, sha256, size: size as u64 })
        .collect()
}

fn studio_files(c: &Connection) -> Result<Vec<StudioFile>, String> {
    // 0035 以前的库（导出自检会拒的旧版本）没有这些列
    let has_path: bool = c.query_row("SELECT EXISTS (SELECT 1 FROM pragma_table_info('kb_files') WHERE name = 'copy_path')", [], |r| r.get(0)).map_err(err)?;
    if !has_path {
        return Ok(vec![]);
    }
    let mut out = library_files(c)?;
    let mut seen: HashSet<String> = out.iter().map(|f| f.path.clone()).collect();
    for sql in SOURCES_SQL {
        let mut st = c.prepare(sql).map_err(err)?;
        let rows: Vec<(Option<String>, Option<String>, Option<i64>)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
        out.extend(source_files(rows.into_iter(), &mut seen));
    }
    Ok(out)
}

fn library_files(c: &Connection) -> Result<Vec<StudioFile>, String> {
    let mut st = c.prepare("SELECT path, sha256, source_meta FROM attachments WHERE path IS NOT NULL ORDER BY id").map_err(err)?;
    let rows: Vec<(Option<String>, Option<String>, Option<String>)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    let sizes: std::collections::HashMap<String, u64> = c
        .prepare("SELECT sha256, size FROM files")
        .and_then(|mut st| st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64)))?.collect())
        .map_err(err)?;
    Ok(recorded_files(rows.into_iter(), |sha| sizes.get(sha).copied()))
}

// ---------------- 导出 ----------------

/// 在主库的锁里读出的全部内容（之后的写文件、自检不占锁）
pub struct Snapshot {
    schema: i64,
    tables: BTreeMap<String, Table>,
    files: Vec<StudioFile>,
    counts: Counts,
    /// 编号永不重用的表用到了几（恢复后接着排）
    sequences: BTreeMap<String, i64>,
    /// 文件夹名用的本地时间
    stamp: String,
}

pub fn snapshot(c: &Connection) -> Result<Snapshot, String> {
    let tables = dump(c)?;
    let mut sequences = sequences(c)?;
    sequences.retain(|t, _| tables.contains_key(t));
    Ok(Snapshot { schema: db::user_version(c)?, tables, files: studio_files(c)?, counts: library_counts(c)?, sequences, stamp: backup::local_stamp()? })
}

fn sequences(c: &Connection) -> Result<BTreeMap<String, i64>, String> {
    // 很旧的版本还没有这样的表
    if !c.table_exists(None::<&str>, "sqlite_sequence").map_err(err)? {
        return Ok(BTreeMap::new());
    }
    let mut st = c.prepare("SELECT name, seq FROM sqlite_sequence").map_err(err)?;
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

/// 照导出时用到的编号接着排：只看现有的行，删掉过的最大编号会重用，撤销就认错行
fn restore_sequences(c: &Connection, want: &BTreeMap<String, i64>) -> Result<(), String> {
    let now = sequences(c)?;
    // 文件是外来的：大得离谱的不收（编号用到头就再也加不进行了）
    for (table, seq) in want.iter().filter(|(t, n)| (1..1 << 48).contains(*n) && now.get(*t).is_none_or(|x| x < *n)) {
        let auto = "SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1 AND sql LIKE '%AUTOINCREMENT%')";
        c.execute("DELETE FROM sqlite_sequence WHERE name = ?1", [table]).map_err(err)?;
        c.execute(&format!("INSERT INTO sqlite_sequence (name, seq) {auto}"), rusqlite::params![table, seq]).map_err(err)?;
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportReport {
    /// 导出文件夹
    pub path: String,
    pub counts: Counts,
    /// 自检：库里 ↔ 按导出重建的临时库，逐表
    pub checks: Vec<Check>,
    /// Studio 里本来就找不到、没能导出的原件（相对 Studio 的路径）
    pub missing_files: Vec<String>,
}

fn write_json(path: &Path, s: &Snapshot, app_version: &str) -> Result<(), String> {
    use std::fmt::Write as _;
    let mut out = String::new();
    let digests: BTreeMap<&String, Digest> = s.tables.iter().map(|(k, t)| (k, t.digest())).collect();
    let _ = writeln!(out, "{{");
    let _ = writeln!(out, "\"format\": {},", J::from(FORMAT));
    let _ = writeln!(out, "\"formatVersion\": {FORMAT_VERSION},");
    let _ = writeln!(out, "\"schemaVersion\": {},", s.schema);
    let _ = writeln!(out, "\"appVersion\": {},", J::from(app_version));
    let _ = writeln!(out, "\"exportedAt\": {},", J::from(crate::text::now_iso()));
    let _ = writeln!(out, "\"digests\": {},", serde_json::to_string(&digests).map_err(err)?);
    let _ = writeln!(out, "\"sequences\": {},", serde_json::to_string(&s.sequences).map_err(err)?);
    let _ = writeln!(out, "\"tables\": {{");
    for (i, (name, t)) in s.tables.iter().enumerate() {
        let _ = writeln!(out, "{}: [", J::from(name.as_str()));
        for (j, r) in t.rows.iter().enumerate() {
            out.push_str(r);
            out.push_str(if j + 1 < t.rows.len() { ",\n" } else { "\n" });
        }
        let _ = writeln!(out, "]{}", if i + 1 < s.tables.len() { "," } else { "" });
    }
    out.push_str("}\n}\n");
    std::fs::write(path, out).map_err(|e| format!("写不了 {JSON_NAME}：{e}"))
}

fn readme(s: &Snapshot, app_version: &str) -> String {
    let c = &s.counts;
    format!(
        "Pith 整库导出\n\n\
         导出时间：{}（App {app_version}，数据库第 {} 版，导出格式版本 {FORMAT_VERSION}）\n\
         内容：文献 {} 条、附件 {} 个、笔记 {} 条、标注 {} 条、集合 {} 个、附件文件 {} 个（{:.1} MB）。\n\n\
         - library.json：整个文献库。tables 下每张表一个列表、一行一条记录，列的含义见项目文档 docs/schema.md；\n  \
         digests 是每张表的行数与摘要，恢复时用来核对。\n\
         - files/：Studio 里的原件，照相对 Studio 的路径放：files/Library/<条目号>/<文件名>（attachments 表的 path 列）、\n  \
         files/Sources/Web/…（web_pages、web_images 的 path 列）、files/Sources/Files/…（kb_files 的 copy_path、kb_images 的 path 列）；\n  \
         files.json 记着每份的路径、SHA-256 和大小。恢复时放回 Studio 的同一个位置（那里已有内容不同的文件不覆盖）。\n\
         - skills/：站主自己的技能（skills/<名字>/SKILL.md），恢复时放回 Studio 的 Skills/（同名的已经有了不换）。\n\n\
         恢复：Pith → 设置 → 整库导出 →「从导出恢复…」，选这个文件夹。\n\
         恢复会替换当时的整个库，替换前自动备份。\n",
        s.stamp,
        s.schema,
        c.items,
        c.attachments,
        c.notes,
        c.annotations,
        c.collections,
        c.files,
        c.bytes as f64 / 1_048_576.0
    )
}

/// 一份原件复制进导出（APFS 上是克隆），核对哈希。不对就删掉、交回 false
fn copy_checked(src: &Path, dst: &Path, sha: &str) -> Result<bool, String> {
    std::fs::create_dir_all(dst.parent().ok_or("原件的路径不对")?).map_err(|e| format!("无法创建导出文件夹：{e}"))?;
    std::fs::copy(src, dst).map_err(|e| format!("复制不了 {}：{e}", src.display()))?;
    // 复制会带上只读；导出里的可以随意删
    if let Ok(meta) = std::fs::metadata(dst) {
        let mut perm = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        let _ = std::fs::set_permissions(dst, perm);
    }
    let ok = zotero_import::util::hash_file(dst).is_ok_and(|(h, _)| h == sha);
    if !ok {
        let _ = std::fs::remove_file(dst);
    }
    Ok(ok)
}

/// 写出导出文件夹（在 `parent` 下新建 `Pith 导出 <时间>`），写完自检。自检不过就删掉，报错。
/// App 里走 [`export_while`]（导出期间换了 Studio 位置就不要这次导出）
#[cfg(test)]
pub fn export(s: &Snapshot, studio: &Studio, parent: &Path, app_version: &str) -> Result<ExportReport, String> {
    export_while(s, studio, parent, app_version, || true)
}

/// 同 [`export`]；改名成正式的文件夹之前问一次 `unchanged`：导出期间换了 Studio 位置就删掉这次导出、报错
pub fn export_while(s: &Snapshot, studio: &Studio, parent: &Path, app_version: &str, unchanged: impl Fn() -> bool) -> Result<ExportReport, String> {
    if !parent.is_dir() {
        return Err("选的位置不是文件夹".into());
    }
    let name = format!("Pith 导出 {}", s.stamp);
    let mut target = parent.join(&name);
    let mut n = 1;
    while target.exists() {
        n += 1;
        target = parent.join(format!("{name}-{n}"));
    }
    let partial = parent.join(format!(".{name}.partial-{}", new_uid()?));
    let result = (|| {
        std::fs::create_dir_all(partial.join(FILES_DIR)).map_err(|e| format!("无法创建导出文件夹：{e}"))?;
        let mut missing = Vec::new();
        let mut listed = Vec::new();
        let taken: HashSet<PathBuf> = s.files.iter().filter_map(|f| studio.abs(&f.path)).collect();
        for f in &s.files {
            let at = studio.abs(&f.path);
            // 不在记着的位置（站主在 Finder 里挪过、还没认回来）：在 Library（或 Sources）里按内容找
            let src = at.clone().filter(|p| file_size(p) == Some(f.size)).or_else(|| {
                let mut others = taken.clone();
                if let Some(p) = &at {
                    others.remove(p);
                }
                let base = if f.path.starts_with("Sources/") { studio.sources() } else { studio.library() };
                crate::originals::find_in(&base, at.as_ref().and_then(|p| p.parent()), &f.sha256, Some(f.size), &others)
            });
            let (Some(src), Some(_)) = (src, studio.abs(&f.path)) else {
                missing.push(f.path.clone());
                continue;
            };
            if copy_checked(&src, &partial.join(FILES_DIR).join(&f.path), &f.sha256)? {
                listed.push(f.clone());
            } else {
                missing.push(f.path.clone());
            }
        }
        std::fs::write(partial.join(FILES_JSON), serde_json::to_vec_pretty(&listed).map_err(err)?).map_err(|e| format!("写不了 {FILES_JSON}：{e}"))?;
        write_json(&partial.join(JSON_NAME), s, app_version)?;
        // 站主的技能：Studio 的 Skills/，跟着导出
        crate::skills::export_user_skills(&studio.skills(), &partial)?;
        std::fs::write(partial.join("README.txt"), readme(s, app_version)).map_err(|e| format!("写不了说明文件：{e}"))?;
        // 自检：按导出完整地准备一次恢复（读、核对摘要、重建临时库、逐表核对、重算全部原件的哈希），
        // 重建出来的每张表都要与库里的一模一样
        let p = prepare_export(&partial, None, true)?;
        let live: BTreeMap<String, Digest> = s.tables.iter().map(|(k, t)| (k.clone(), t.digest())).collect();
        let checks = compare(&live, &p.rebuilt);
        if let Some(bad) = checks.iter().find(|c| !c.ok) {
            return Err(format!("导出自检没通过（{}），已删除这次导出", bad.label));
        }
        let missing_after: HashSet<&String> = p.missing.iter().collect();
        if p.files.len() != listed.len() || missing.iter().any(|m| !missing_after.contains(m)) {
            return Err("导出自检没通过：原件对不上，已删除这次导出".into());
        }
        if !unchanged() {
            return Err("导出时换了 Studio 位置，已删除这次导出，请再导一次。".into());
        }
        Ok((checks, missing))
    })();
    match result {
        Ok((checks, missing_files)) => {
            std::fs::rename(&partial, &target).map_err(|e| format!("导出写完了，但改不了文件夹名：{e}（在 {}）", partial.display()))?;
            Ok(ExportReport { path: target.display().to_string(), counts: s.counts.clone(), checks, missing_files })
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&partial);
            Err(e)
        }
    }
}

// ---------------- 读导出 ----------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Envelope {
    schema_version: i64,
    app_version: String,
    exported_at: String,
    digests: BTreeMap<String, Digest>,
    /// 3.7.1 起有
    #[serde(default)]
    sequences: BTreeMap<String, i64>,
    tables: BTreeMap<String, Vec<serde_json::Map<String, J>>>,
}

fn read_envelope(dir: &Path) -> Result<Envelope, String> {
    let path = dir.join(JSON_NAME);
    let text = std::fs::read_to_string(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound { format!("这个文件夹里没有 {JSON_NAME}，不是 Pith 的整库导出") } else { format!("读不了 {JSON_NAME}：{e}") }
    })?;
    let v: J = serde_json::from_str(&text).map_err(|e| format!("{JSON_NAME} 不完整或已损坏：{e}"))?;
    if v.get("format").and_then(J::as_str) != Some(FORMAT) {
        return Err(format!("{JSON_NAME} 不是 Pith 的整库导出"));
    }
    match v.get("formatVersion").and_then(J::as_i64) {
        Some(FORMAT_VERSION) => {}
        Some(n) if n > FORMAT_VERSION => return Err(format!("这份导出的格式版本（{n}）比这个 App 新，请用新版 App 恢复")),
        Some(n) if n >= 1 => return Err(OLD_EXPORT.into()),
        _ => return Err(format!("{JSON_NAME} 的格式版本不对")),
    }
    let env = parse_envelope(v)?;
    // 当前格式的导出都在清库以后；万一有更早的数据库版本，也当旧版本的导出
    if env.schema_version < db::RESET_VERSION {
        return Err(OLD_EXPORT.into());
    }
    Ok(env)
}

/// 3.0.0 以前的导出：里面的旧数据 3.0.0 清掉了，不恢复
const OLD_EXPORT: &str = "这是 3.0.0 以前的旧版本导出，3.0.0 不再恢复它";

/// 读出导出里的表和摘要，不看格式版本（`read_envelope` 先看过；升级测试读冻结的旧样本库也用它）
fn parse_envelope(v: J) -> Result<Envelope, String> {
    let env: Envelope = serde_json::from_value(v).map_err(|e| format!("{JSON_NAME} 的内容不对：{e}"))?;
    if env.schema_version < 1 || env.schema_version > db::latest() {
        return Err(format!("这份导出的数据库版本（第 {} 版）比这个 App 新（支持到第 {} 版），请用新版 App 恢复", env.schema_version, db::latest()));
    }
    if env.digests.keys().ne(env.tables.keys()) {
        return Err(format!("{JSON_NAME} 不完整：表与校验值对不上"));
    }
    Ok(env)
}

fn file_size(p: &Path) -> Option<u64> {
    std::fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| m.len())
}

/// 导出里的原件清单（`files.json`）。路径只认相对 Studio、每段都是普通名字的（导出文件夹是外来的，别让它写到 Studio 外面）
fn manifest(dir: &Path) -> Result<Vec<StudioFile>, String> {
    let at = dir.join(FILES_JSON);
    if !at.exists() {
        return Ok(vec![]);
    }
    let bytes = std::fs::read(&at).map_err(|e| format!("读不了 {FILES_JSON}：{e}"))?;
    let list: Vec<StudioFile> = serde_json::from_slice(&bytes).map_err(|e| format!("{FILES_JSON} 读不懂：{e}"))?;
    let probe = Studio::new(PathBuf::from("/"));
    if list.iter().any(|f| probe.abs(&f.path).is_none() || f.path.split('/').next().is_some_and(|s| s.eq_ignore_ascii_case("Decks")) || f.path.split('/').any(|s| s.starts_with('.')) || f.sha256.len() != 64 || !f.sha256.bytes().all(|b| b.is_ascii_hexdigit())) {
        return Err(format!("{FILES_JSON} 里的路径不对"));
    }
    Ok(list)
}

/// 导出里记着的原件（library.json 的 attachments 表）
fn envelope_files(env: &Envelope) -> Vec<StudioFile> {
    let sizes: std::collections::HashMap<String, u64> = env
        .tables
        .get("files")
        .into_iter()
        .flatten()
        .filter_map(|r| Some((r.get("sha256")?.as_str()?.to_string(), r.get("size")?.as_u64()?)))
        .collect();
    let s = |r: &serde_json::Map<String, J>, k: &str| r.get(k).and_then(J::as_str).map(str::to_string);
    let rows = env.tables.get("attachments").into_iter().flatten().map(|r| (s(r, "path"), s(r, "sha256"), s(r, "source_meta")));
    let mut out = recorded_files(rows, |sha| sizes.get(sha).copied());
    let mut seen: HashSet<String> = out.iter().map(|f| f.path.clone()).collect();
    let n = |r: &serde_json::Map<String, J>, k: &str| r.get(k).and_then(J::as_i64);
    for (table, path, size) in [("web_pages", "path", "size"), ("web_images", "path", "size"), ("kb_files", "copy_path", "bytes"), ("kb_images", "path", "size")] {
        let rows = env.tables.get(table).into_iter().flatten().map(|r| (s(r, path), s(r, "sha256"), n(r, size)));
        out.extend(source_files(rows, &mut seen));
    }
    out
}

/// 记着的原件里，导出里没有（`listed` 以外）、Studio 里那个位置也没有的
fn missing_of(recorded: &[StudioFile], listed: &HashSet<&str>, studio: Option<&Studio>) -> Vec<String> {
    recorded
        .iter()
        .filter(|f| !listed.contains(f.path.as_str()))
        .filter(|f| studio.and_then(|s| s.abs(&f.path)).is_none_or(|p| file_size(&p) != Some(f.size)))
        .map(|f| f.path.clone())
        .collect()
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportPreview {
    pub path: String,
    pub exported_at: String,
    pub app_version: String,
    pub schema_version: i64,
    pub counts: Counts,
    /// 导出里没有（或大小不对）、Studio 里也没有的原件个数
    pub missing_files: usize,
}

/// 恢复前的预览：读 library.json、核对每张表的摘要、看原件在不在（只看大小，恢复时再算哈希）。
pub fn inspect(dir: &Path, studio: &Studio) -> Result<ExportPreview, String> {
    let env = read_envelope(dir)?;
    verify_envelope(&env)?;
    let listed = manifest(dir)?;
    let present: HashSet<&str> = listed.iter().filter(|f| file_size(&dir.join(FILES_DIR).join(&f.path)) == Some(f.size)).map(|f| f.path.as_str()).collect();
    let missing = missing_of(&envelope_files(&env), &present, Some(studio)).len();
    let bytes = env.tables.get("files").into_iter().flatten().filter_map(|r| r.get("size").and_then(J::as_u64)).sum();
    Ok(ExportPreview {
        path: dir.display().to_string(),
        exported_at: env.exported_at.clone(),
        app_version: env.app_version.clone(),
        schema_version: env.schema_version,
        counts: counts(|t| env.tables.get(t).map_or(0, Vec::len), bytes),
        missing_files: missing,
    })
}

/// library.json 的内容与它记下的摘要一致（没有被改过、没有截断）
fn verify_envelope(env: &Envelope) -> Result<(), String> {
    let scratch = Connection::open_in_memory().map_err(err)?;
    let mut c = scratch;
    db::upgrade(&mut c, &db::MIGRATIONS[..env.schema_version as usize], None)?;
    for (t, rows) in &env.tables {
        let cols = columns(&c, t)?;
        if cols.is_empty() {
            return Err(format!("导出里有这个版本没有的表 {t}"));
        }
        let lines = rows.iter().map(|r| parse_row(t, &cols, r, true).map(|(l, _)| l)).collect::<Result<Vec<_>, _>>()?;
        if Some(&Table { columns: cols, rows: lines }.digest()) != env.digests.get(t) {
            return Err(format!("{JSON_NAME} 里的「{}」与导出时记下的校验值对不上：文件可能被改过或损坏了", label(t)));
        }
    }
    Ok(())
}

// ---------------- 恢复 ----------------

/// 临时文件：离开作用域时删除（连同 SQLite 的附属文件）
struct TmpFile(PathBuf);

impl Drop for TmpFile {
    fn drop(&mut self) {
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", self.0.display()));
        }
    }
}

/// 准备好的恢复来源：一个已升到最新版本的临时库（离开作用域时删除），以及要放进文件库的附件。
pub struct Prepared {
    // 字段按声明顺序释放：先关连接，再删临时文件
    conn: Connection,
    _tmp: TmpFile,
    /// 备份的文件名 / 导出文件夹
    pub source: String,
    pub from_schema: i64,
    /// 从导出恢复：逐表核对（导出 ↔ 重建的库）
    pub checks: Vec<Check>,
    /// 从导出恢复：按导出时的版本重建出来的各表（升级之前）
    rebuilt: BTreeMap<String, Table>,
    /// 导出里要放回 Studio 的原件：(导出里的位置, 清单里的一条)
    files: Vec<(PathBuf, StudioFile)>,
    /// 导出里没有、Studio 里也没有的原件（相对 Studio 的路径）
    missing: Vec<String>,
}

fn open_temp() -> Result<(Connection, TmpFile), String> {
    let tmp = TmpFile(std::env::temp_dir().join(format!("researchlab-restore-{}.db", new_uid()?)));
    let c = Connection::open(&tmp.0).map_err(|e| format!("无法创建临时数据库：{e}"))?;
    c.execute_batch("PRAGMA journal_mode = DELETE; PRAGMA foreign_keys = ON;").map_err(err)?;
    Ok((c, tmp))
}

/// 准备从备份恢复：复制到临时库 → 检查 → 升到最新版本。
pub fn prepare_backup(backups: &Path, file_name: &str) -> Result<Prepared, String> {
    let path = backup::resolve(backups, file_name)?;
    let (src, from) = backup::open_checked(&path, db::latest())?;
    let (mut conn, tmp) = open_temp()?;
    backup::copy_into(&src, &mut conn)?;
    drop(src);
    db::upgrade(&mut conn, db::MIGRATIONS, None).map_err(|e| format!("这份备份升级到新版本时出错：{e}"))?;
    Ok(Prepared { conn, _tmp: tmp, source: file_name.to_string(), from_schema: from, checks: vec![], rebuilt: BTreeMap::new(), files: vec![], missing: vec![] })
}

/// 准备从导出恢复：读 → 核对摘要 → 按导出时的版本建临时库并写入 → 逐表核对 → 升到最新版本。
/// `studio`：导出里缺的原件，Studio 里那个位置有也行。`hash_all`：现在就重算导出里全部原件的哈希（导出自检用；恢复时放回那一步会算）。
pub fn prepare_export(dir: &Path, studio: Option<&Studio>, hash_all: bool) -> Result<Prepared, String> {
    let env = read_envelope(dir)?;
    let (conn, tmp) = open_temp()?;
    let mut p = Prepared {
        conn,
        _tmp: tmp,
        source: dir.display().to_string(),
        from_schema: env.schema_version,
        checks: vec![],
        rebuilt: BTreeMap::new(),
        files: vec![],
        missing: vec![],
    };
    db::upgrade(&mut p.conn, &db::MIGRATIONS[..env.schema_version as usize], None)?;
    let written = load(&mut p.conn, &env.tables, true)?;
    restore_sequences(&p.conn, &env.sequences)?;
    // 1. 导出里的行 ↔ 导出时记下的摘要（文件没被改过）；2. 读回来 ↔ 摘要（写入的值与读出的一致，例如类型没变）
    let written_ok = compare(&env.digests, &written);
    p.rebuilt = dump(&p.conn)?;
    p.checks = compare(&env.digests, &p.rebuilt);
    for (c, w) in p.checks.iter_mut().zip(&written_ok) {
        c.ok = c.ok && w.ok;
    }
    if let Some(bad) = p.checks.iter().find(|c| !c.ok) {
        return Err(format!("按导出重建的库与导出对不上（{}），没有恢复", bad.label));
    }
    for f in manifest(dir)? {
        let path = dir.join(FILES_DIR).join(&f.path);
        if file_size(&path) != Some(f.size) || (hash_all && !zotero_import::util::hash_file(&path).is_ok_and(|(h, _)| h == f.sha256)) {
            continue;
        }
        p.files.push((path, f));
    }
    let listed: HashSet<&str> = p.files.iter().map(|(_, f)| f.path.as_str()).collect();
    p.missing = missing_of(&envelope_files(&env), &listed, studio);
    db::upgrade(&mut p.conn, db::MIGRATIONS, None).map_err(|e| format!("这份导出升级到新版本时出错：{e}"))?;
    Ok(p)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    /// 备份的文件名 / 导出文件夹
    pub source: String,
    /// 恢复前自动做的备份（文件名）
    pub safety_backup: Option<String>,
    pub from_schema: i64,
    pub to_schema: i64,
    pub counts: Counts,
    /// 从导出恢复：逐表核对（导出 ↔ 库里）
    pub checks: Vec<Check>,
    pub files_copied: usize,
    /// Studio 里那个位置已有内容不同的文件，没覆盖
    pub files_kept: usize,
    /// 恢复后库里记着、Studio 里没有的原件
    pub missing_files: usize,
}

/// 一份原件放回 Studio：那里没有的放回去（交回 Some(true)），有且内容相同的跳过（Some(false)），有但内容不同的不覆盖（None）
/// 没放成时，这次新建的空文件夹清掉（有东西的 `remove_dir` 删不动）
fn put_back(studio: &Studio, src: &Path, f: &StudioFile) -> Result<Option<bool>, String> {
    let mut made = Vec::new();
    let done = put_back_in(studio, src, f, &mut made);
    if done.is_err() {
        for dir in made.iter().rev() {
            let _ = std::fs::remove_dir(dir);
        }
    }
    done
}

fn put_back_in(studio: &Studio, src: &Path, f: &StudioFile, made: &mut Vec<PathBuf>) -> Result<Option<bool>, String> {
    let dst = studio.abs(&f.path).ok_or("原件的路径不对")?;
    // 各级文件夹（Library/<条目>/…、Sources/…）须是实际文件夹，没有的逐级建，不跟着软链接放到 Studio 外面
    let (parent, _) = f.path.rsplit_once('/').ok_or("原件的路径不对")?;
    let dir = crate::studio::real_dirs_noting(&studio.root, parent, made)?;
    if std::fs::symlink_metadata(&dst).is_ok() {
        let same = file_size(&dst) == Some(f.size) && zotero_import::util::hash_file(&dst).is_ok_and(|(h, _)| h == f.sha256);
        return Ok(same.then_some(false));
    }
    let dir = dir.as_path();
    let tmp = dir.join(format!(".incoming-{}", new_uid()?));
    let done = std::fs::copy(src, &tmp).map_err(|e| e.to_string()).and_then(|_| {
        if !zotero_import::util::hash_file(&tmp).is_ok_and(|(h, _)| h == f.sha256) {
            return Err("导出里的文件坏了".to_string());
        }
        let mut perm = std::fs::metadata(&tmp).map_err(|e| e.to_string())?.permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(&tmp, perm).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &dst).map_err(|e| e.to_string())
    });
    if let Err(e) = done {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(Some(true))
}

/// 在主库的锁里执行：原件放回 Studio → 整库复制进主库。调用前已做好「恢复前」备份。
pub fn apply(live: &mut Connection, studio: &Studio, p: Prepared, safety_backup: Option<String>) -> Result<RestoreReport, String> {
    // 授权沿用当前库，避免恢复出已经断开的客户端；当前库打不开时算没有授权。
    let auth = metadata::setting(live, AUTH).ok().flatten();
    metadata::put_setting(&p.conn, AUTH, auth.as_deref())?;
    let (mut copied, mut kept) = (0, 0);
    for (src, f) in &p.files {
        // 放不回去的（导出里的文件坏了、盘满）：算作缺失
        match put_back(studio, src, f) {
            Ok(Some(true)) => copied += 1,
            Ok(Some(false)) | Err(_) => {}
            Ok(None) => kept += 1,
        }
    }
    // 本机 MCP 记下的撤销步（备份里可能有）对不上换进来的库：和整库一起换成空的
    crate::edit::undo::clear_stash(&p.conn)?;
    backup::copy_into(&p.conn, live)?;
    let missing = studio_files(live)?.iter().filter(|f| studio.abs(&f.path).is_none_or(|a| file_size(&a) != Some(f.size))).count();
    Ok(RestoreReport {
        source: p.source.clone(),
        safety_backup,
        from_schema: p.from_schema,
        to_schema: db::user_version(live)?,
        counts: library_counts(live)?,
        checks: p.checks.clone(),
        files_copied: copied,
        files_kept: kept,
        missing_files: missing,
    })
}

pub mod commands;

#[cfg(test)]
pub(crate) mod tests;
