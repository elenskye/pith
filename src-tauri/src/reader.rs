//! 阅读（Phase 4；1.2.0 第 4 期阅读器换成 engine-pdf 的套件）：PDF 标注与阅读位置。
//! 七种能新建的标注：高亮、下划线、删除线（`strikeout`）、便签（`note`）、文本框（Zotero 的 `text`）、手绘（`ink`）、
//! 形状（`shape`：矩形、椭圆、直线、箭头）。删除线和形状是 Pith 自己的种类（Zotero 没有），位置照样是 PDF 坐标的 JSON。
//! 标注只存在库里，PDF 原文件不动；要时导出一份带标注的副本（`reader::export`）。
//! 规则：
//! - 位置与 Zotero 同格式：`{"pageIndex":0,"rects":[[x1,y1,x2,y2]]}`，PDF 用户空间坐标（pt，原点在页面左下）；
//!   排序键 `页|字符偏移|距页顶`（`00000|000123|00079`）。Zotero 导入的标注原样显示，不用转换。
//! - 界面只传选区的原始矩形与文字；合并成行、取整、算排序键、整理摘录文字都在这里做。
//! - 回收站里的附件（或它所属的文献在回收站）只能看，不能加改标注；来自 PDF 文件本身的标注（Zotero 的 external）只读。
//! - 删除标注 = 写 `deleted_at`（界面可撤销）；附件永久删除时随之删除。
//! - 返回受影响的文档（`search::DocRef`），命令层据此更新搜索索引（标注原文与评论在索引里）。

use crate::common::{Tx, err, new_uid};
use crate::library::Parent;
use crate::search::DocRef;
use crate::text;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// 能在 App 里阅读的附件（SQL 片段，别名 a = attachments、f = files）：有文件、文件在、是 PDF
pub const READABLE: &str =
    "(a.sha256 IS NOT NULL AND a.status = 'ok' AND (IFNULL(f.ext, '') = 'pdf' OR IFNULL(a.content_type, '') = 'application/pdf'))";

/// 默认颜色（Zotero 黄）
pub const DEFAULT_COLOR: &str = "#ffd400";

/// 选中文字的上限（再长就请用户分段）
const MAX_TEXT: usize = 20_000;
const MAX_COMMENT: usize = 50_000;
const MAX_RECTS: usize = 2_000;

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReaderDoc {
    pub id: i64,
    pub title: String,
    pub parent: Option<Parent>,
    pub size: Option<i64>,
    /// 不为空 = 只能看、不能加改标注，值是原因
    pub readonly: Option<String>,
    /// 上次读到哪（Zotero 阅读状态同格式），没有为 None
    pub state: Option<Value>,
    /// 本机 PDF 打开时的内容编号，存阅读位置用
    pub file_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct Annotation {
    pub id: i64,
    pub uid: String,
    /// highlight / underline / note / image / ink / text
    pub kind: String,
    pub page_index: i64,
    pub page_label: Option<String>,
    /// 原样的位置 JSON；坏了为 null（界面不画，列表照常显示）
    pub position: Value,
    pub sort_key: String,
    pub text: Option<String>,
    pub comment: Option<String>,
    pub color: Option<String>,
    pub tags: Vec<String>,
    pub author_name: Option<String>,
    /// 来自 PDF 文件本身（只读）
    pub is_external: bool,
    pub editable: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// 界面新建标注时传来的内容
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewAnnotation {
    pub attachment_id: i64,
    /// highlight / underline / note
    pub kind: String,
    pub page_index: i64,
    pub page_label: Option<String>,
    /// 页面框（PDF 坐标的 viewBox：[x1, y1, x2, y2]），用来检查矩形、算「距页顶」
    pub page_box: [f64; 4],
    /// 选区的矩形（PDF 坐标，一段文字一个，未合并）；便签为一个图标框
    pub rects: Vec<[f64; 4]>,
    pub text: Option<String>,
    pub comment: Option<String>,
    pub color: Option<String>,
    /// 选区开头在本页文字里的位置（排序用），不知道就不填
    pub char_offset: Option<i64>,
    /// 手绘：几笔，每笔是 [x, y, x, y, …]（PDF 坐标，Zotero 的 paths）
    #[serde(default)]
    pub paths: Option<Vec<Vec<f64>>>,
    /// 手绘、形状的线宽（pt）
    #[serde(default)]
    pub width: Option<f64>,
    /// 文本框的字号（pt）
    #[serde(default)]
    pub font_size: Option<f64>,
    /// 形状：rectangle / ellipse / line / arrow
    #[serde(default)]
    pub shape: Option<String>,
    /// 直线、箭头：[起点 x, 起点 y, 终点 x, 终点 y]
    #[serde(default)]
    pub points: Option<[f64; 4]>,
    /// 文字标注跨到下一页（1.2.0 第 7 期，Zotero 的 `nextPageRects`）：下一页上选区的矩形（未合并）
    #[serde(default)]
    pub next_page_rects: Option<Vec<[f64; 4]>>,
    /// 下一页的页面框（裁矩形用；不给照这一页的）
    #[serde(default)]
    pub next_page_box: Option<[f64; 4]>,
}

impl NewAnnotation {
    /// 测试拼一条用：别的字段都空着
    #[cfg(test)]
    pub fn blank() -> NewAnnotation {
        NewAnnotation {
            attachment_id: 0,
            kind: String::new(),
            page_index: 0,
            page_label: None,
            page_box: [0.0, 0.0, 612.0, 792.0],
            rects: Vec::new(),
            text: None,
            comment: None,
            color: None,
            char_offset: None,
            paths: None,
            width: None,
            font_size: None,
            shape: None,
            points: None,
            next_page_rects: None,
            next_page_box: None,
        }
    }
}

const SHAPES: [&str; 4] = ["rectangle", "ellipse", "line", "arrow"];

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationPatch {
    pub color: Option<String>,
    pub comment: Option<String>,
    pub text: Option<String>,
    /// 挪了一段：[dx, dy]（PDF 坐标）。便签、文本框、手绘、形状能挪；文字标注跟着字，不挪
    #[serde(default)]
    pub moved: Option<[f64; 2]>,
    /// 拉了大小（1.2.0 第 7 期）：新的位置。文本框、矩形、椭圆给 rects（一个框）；直线、箭头再给 points；手绘给 paths（笔数、点数不变）
    #[serde(default)]
    pub reshaped: Option<Reshaped>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reshaped {
    #[serde(default)]
    pub rects: Vec<[f64; 4]>,
    #[serde(default)]
    pub points: Option<[f64; 4]>,
    #[serde(default)]
    pub paths: Option<Vec<Vec<f64>>>,
}

// ---------------- 附件 ----------------

/// 附件不在回收站、所属文献也不在：None；否则返回原因
fn trash_reason(c: &Connection, id: i64) -> Result<Option<String>, String> {
    let row: Option<(Option<String>, Option<String>)> = c
        .query_row(
            "SELECT a.deleted_at, i.deleted_at FROM attachments a LEFT JOIN items i ON i.id = a.item_id WHERE a.id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(err)?;
    Ok(match row.ok_or("找不到这个附件，可能已被删除")? {
        (Some(_), _) => Some("这个附件在回收站里，只能阅读；恢复后才能加标注".into()),
        (None, Some(_)) => Some("所属文献在回收站里，只能阅读；恢复后才能加标注".into()),
        _ => None,
    })
}

/// 打开阅读器要的信息。不是 PDF、文件缺失时报错（界面改用系统程序打开）。
pub fn reader_get(c: &Connection, id: i64) -> Result<ReaderDoc, String> {
    type Row = (bool, String, Option<String>, Option<i64>, Option<i64>, Option<String>, Option<String>);
    let row: Option<Row> = c
        .query_row(
            &format!(
                "SELECT {READABLE}, a.status, COALESCE(a.title, a.original_name), f.size, a.item_id, i.title,
                        (SELECT state FROM reader_states s WHERE s.attachment_id = a.id)
                   FROM attachments a LEFT JOIN files f ON f.sha256 = a.sha256 LEFT JOIN items i ON i.id = a.item_id
                  WHERE a.id = ?1"
            ),
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
        .optional()
        .map_err(err)?;
    let (readable, status, title, size, item, item_title, state) = row.ok_or("找不到这个附件，可能已被删除")?;
    if !readable {
        return Err(if status == "missing" {
            "这个附件的文件缺失，导入时就没有找到".into()
        } else {
            "这个附件不是 PDF，App 里还不能阅读；请用「打开」交给系统程序".into()
        });
    }
    Ok(ReaderDoc {
        id,
        title: title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "PDF".into()),
        parent: item.map(|i| Parent { kind: "item".into(), id: i, title: item_title }),
        size,
        readonly: trash_reason(c, id)?,
        state: state.and_then(|s| serde_json::from_str(&s).ok()),
        file_sha256: None,
    })
}

// ---------------- 阅读位置 ----------------

fn finite(v: &Value, lo: f64, hi: f64) -> Option<f64> {
    v.as_f64().filter(|x| x.is_finite() && (lo..=hi).contains(x))
}

/// 只留认识的键，值不合理的丢掉；pageIndex 必须有。
pub fn clean_state(state: &Value) -> Result<Value, String> {
    let o = state.as_object().ok_or("阅读位置格式不对")?;
    let page = o.get("pageIndex").and_then(Value::as_i64).filter(|p| (0..1_000_000).contains(p)).ok_or("阅读位置缺少页码")?;
    let mut out = Map::new();
    out.insert("pageIndex".into(), json!(page));
    match o.get("scale") {
        Some(Value::String(s)) if ["page-width", "page-fit", "auto", "page-actual"].contains(&s.as_str()) => {
            out.insert("scale".into(), json!(s));
        }
        Some(v) => {
            if let Some(x) = finite(v, 0.1, 10.0) {
                out.insert("scale".into(), json!(x));
            }
        }
        None => {}
    }
    for k in ["top", "left"] {
        if let Some(x) = o.get(k).and_then(|v| finite(v, -1e6, 1e6)) {
            out.insert(k.into(), json!((x * 100.0).round() / 100.0));
        }
    }
    if let Some(r) = o.get("rotation").and_then(Value::as_i64).filter(|r| [0, 90, 180, 270].contains(r)) {
        out.insert("rotation".into(), json!(r));
    }
    Ok(Value::Object(out))
}

/// 记下读到哪（不改附件的修改时间；回收站里的也记）
pub fn reader_save_state(c: &Connection, id: i64, state: &Value) -> Result<(), String> {
    let state = clean_state(state)?;
    trash_reason(c, id)?; // 附件要存在
    c.execute(
        "INSERT INTO reader_states (attachment_id, state, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT (attachment_id) DO UPDATE SET state = excluded.state, updated_at = excluded.updated_at",
        params![id, state.to_string(), text::now_iso()],
    )
    .map_err(err)?;
    Ok(())
}

pub fn local_state(c: &Connection, sha256: &str) -> Result<Option<Value>, String> {
    let state: Option<String> = c.query_row("SELECT state FROM local_reader_states WHERE sha256 = ?1", [sha256], |r| r.get(0)).optional().map_err(err)?;
    Ok(state.and_then(|s| serde_json::from_str(&s).ok()))
}

const LOCAL_STATE_LIMIT: i64 = 1000;

/// 按打开时的内容记位置，只留最近读过的 1000 份。
pub fn local_save_state(c: &Connection, sha256: &str, state: &Value) -> Result<(), String> {
    let state = clean_state(state)?;
    let tx = Tx::begin(c)?;
    tx.execute(
        "INSERT INTO local_reader_states (sha256, state, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT (sha256) DO UPDATE SET state = excluded.state, updated_at = excluded.updated_at",
        params![sha256, state.to_string(), text::now_iso()],
    ).map_err(err)?;
    tx.execute(
        "DELETE FROM local_reader_states WHERE sha256 IN (
           SELECT sha256 FROM local_reader_states WHERE sha256 <> ?1 ORDER BY updated_at DESC, rowid DESC LIMIT -1 OFFSET ?2
         )",
        params![sha256, LOCAL_STATE_LIMIT - 1],
    ).map_err(err)?;
    tx.commit()
}

// ---------------- 标注 ----------------

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// 选区矩形 → 一行一个（或一行里隔开的几段）矩形：
/// 每个先规整成 x1 < x2、y1 < y2 并裁到页面框里，太小的丢掉；纵向重叠过半的算同一行，同一行里挨着的（间隔小于 0.6 个行高）并成一个。
/// 结果从上到下、从左到右，坐标取 3 位小数（与 Zotero 相同）。
pub fn merge_rects(rects: &[[f64; 4]], page_box: [f64; 4]) -> Vec<[f64; 4]> {
    let [bx1, by1, bx2, by2] = page_box;
    let mut rs: Vec<[f64; 4]> = rects
        .iter()
        .filter(|r| r.iter().all(|v| v.is_finite()))
        .map(|r| [r[0].min(r[2]).max(bx1), r[1].min(r[3]).max(by1), r[0].max(r[2]).min(bx2), r[1].max(r[3]).min(by2)])
        .filter(|r| r[2] - r[0] >= 0.5 && r[3] - r[1] >= 0.5)
        .collect();
    // 从上到下（PDF 坐标 y 向上：上沿大的在前），同高时从左到右
    rs.sort_by(|a, b| b[3].total_cmp(&a[3]).then(a[0].total_cmp(&b[0])));
    let mut lines: Vec<Vec<[f64; 4]>> = Vec::new();
    for r in rs {
        let h = r[3] - r[1];
        let same = lines.last().is_some_and(|line| {
            let (ly1, ly2) = line.iter().fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x[1]), b.max(x[3])));
            let overlap = r[3].min(ly2) - r[1].max(ly1);
            overlap > 0.5 * h.min(ly2 - ly1)
        });
        if same {
            lines.last_mut().unwrap().push(r);
        } else {
            lines.push(vec![r]);
        }
    }
    let mut out = Vec::new();
    for mut line in lines {
        line.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let mut cur = line[0];
        for r in &line[1..] {
            let h = (cur[3] - cur[1]).min(r[3] - r[1]);
            if r[0] - cur[2] < 0.6 * h {
                cur = [cur[0], cur[1].min(r[1]), cur[2].max(r[2]), cur[3].max(r[3])];
            } else {
                out.push(cur);
                cur = *r;
            }
        }
        out.push(cur);
    }
    out.into_iter().map(|r| r.map(round3)).collect()
}

/// 排序键：`页|字符偏移|距页顶`，与 Zotero 的 sortIndex 相同（5|6|5 位，补零）
pub fn sort_key(page_index: i64, char_offset: i64, top: f64) -> String {
    let top = if top.is_finite() { top.max(0.0).floor() as i64 } else { 0 };
    format!("{:05}|{:06}|{:05}", page_index.clamp(0, 99_999), char_offset.clamp(0, 999_999), top.min(99_999))
}

/// `#RRGGBB` → 小写；不填用默认黄
fn clean_color(c: Option<&str>) -> Result<String, String> {
    let c = c.map(str::trim).filter(|c| !c.is_empty()).unwrap_or(DEFAULT_COLOR);
    let ok = c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit());
    if ok { Ok(c.to_ascii_lowercase()) } else { Err(format!("颜色格式不对：{c}")) }
}

/// 评论：去掉首尾空白，空的存 NULL
fn clean_comment(c: Option<&str>) -> Result<Option<String>, String> {
    let c = c.map(str::trim).filter(|c| !c.is_empty());
    if c.is_some_and(|c| c.chars().count() > MAX_COMMENT) {
        return Err("评论太长（超过 5 万字）".into());
    }
    Ok(c.map(str::to_string))
}

fn check_text_len(t: &str) -> Result<(), String> {
    if t.chars().count() > MAX_TEXT { Err("选中的文字太长（超过 2 万字），请分段高亮".into()) } else { Ok(()) }
}

const SELECT: &str = "SELECT an.id, an.uid, an.kind, an.page_index, an.page_label, an.position, an.sort_key, an.text, an.comment, an.color,
                             an.author_name, an.is_external, an.created_at, an.updated_at, t.name
                        FROM annotations an LEFT JOIN annotation_tags x ON x.annotation_id=an.id
                        LEFT JOIN tags t ON t.id=x.tag_id";

/// 位置先留原文，续读只解本页的位置。
pub(crate) fn annotation_rows(c: &Connection, attachment_id: i64, editable: Option<bool>, only: Option<i64>) -> Result<Vec<Annotation>, String> {
    let mut st = c.prepare_cached(&format!("{SELECT} WHERE an.attachment_id = ?1 AND ((?2 IS NULL AND an.deleted_at IS NULL) OR an.id=?2) ORDER BY an.sort_key, an.id, t.name")).map_err(err)?;
    let mut list = Vec::<Annotation>::new();
    let mut rows = st.query(rusqlite::params![attachment_id, only]).map_err(err)?;
    while let Some(r) = rows.next().map_err(err)? {
        let id = r.get(0).map_err(err)?;
        if list.last().is_none_or(|a| a.id != id) {
            let external: bool = r.get(11).map_err(err)?;
            list.push(Annotation {
                id,
                uid: r.get(1).map_err(err)?,
                kind: r.get(2).map_err(err)?,
                page_index: r.get(3).map_err(err)?,
                page_label: r.get(4).map_err(err)?,
                position: if editable.is_some() {
                    serde_json::from_str(&r.get::<_, String>(5).map_err(err)?).unwrap_or(Value::Null)
                } else {
                    Value::String(r.get(5).map_err(err)?)
                },
                sort_key: r.get(6).map_err(err)?,
                text: r.get(7).map_err(err)?,
                comment: r.get(8).map_err(err)?,
                color: r.get(9).map_err(err)?,
                tags: Vec::new(),
                author_name: r.get(10).map_err(err)?,
                is_external: external,
                editable: editable == Some(true) && !external,
                created_at: r.get(12).map_err(err)?,
                updated_at: r.get(13).map_err(err)?,
            });
        }
        if let Some(tag) = r.get(14).map_err(err)? {
            list.last_mut().unwrap().tags.push(tag);
        }
    }
    Ok(list)
}

/// 一个附件的标注（不含已删除的），按页内顺序
pub fn annotations_list(c: &Connection, attachment_id: i64) -> Result<Vec<Annotation>, String> {
    let editable = trash_reason(c, attachment_id)?.is_none();
    annotation_rows(c, attachment_id, Some(editable), None)
}

fn annotation_get(c: &Connection, id: i64) -> Result<Annotation, String> {
    let att: i64 = c
        .query_row("SELECT attachment_id FROM annotations WHERE id = ?1", [id], |r| r.get(0))
        .optional()
        .map_err(err)?
        .ok_or("找不到这条标注，可能已被删除")?;
    let editable = trash_reason(c, att)?.is_none();
    annotation_rows(c, att, Some(editable), Some(id))?.pop().ok_or_else(|| "找不到这条标注".into())
}

/// 新建标注。返回新标注与要更新的搜索文档。
pub fn annotation_create(c: &Connection, n: &NewAnnotation) -> Result<(Annotation, Vec<DocRef>), String> {
    let readable: Option<bool> = c
        .query_row(
            &format!("SELECT {READABLE} FROM attachments a LEFT JOIN files f ON f.sha256 = a.sha256 WHERE a.id = ?1"),
            [n.attachment_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?;
    match readable {
        None => return Err("找不到这个附件，可能已被删除".into()),
        Some(false) => return Err("只能给 PDF 附件加标注".into()),
        Some(true) => {}
    }
    if let Some(why) = trash_reason(c, n.attachment_id)? {
        return Err(why);
    }
    if !(0..100_000).contains(&n.page_index) {
        return Err("页码不对".into());
    }
    let b = n.page_box;
    if !b.iter().all(|v| v.is_finite()) || b[2] - b[0] < 1.0 || b[3] - b[1] < 1.0 {
        return Err("页面大小不对".into());
    }
    if (n.kind != "ink" && n.rects.is_empty()) || n.rects.len() > MAX_RECTS {
        return Err("没有选中内容".into());
    }
    let width = n.width.filter(|w| w.is_finite() && *w > 0.0).map(|w| round3(w.min(40.0)));
    let (rects, text, extra) = match n.kind.as_str() {
        "highlight" | "underline" | "strikeout" => {
            let text = text::excerpt(n.text.as_deref().unwrap_or(""));
            if text.is_empty() {
                return Err("没有选中文字（这一页可能是扫描图片，没有文字层）".into());
            }
            check_text_len(&text)?;
            let next = n.next_page_rects.as_deref().unwrap_or_default();
            if next.len() > MAX_RECTS {
                return Err("选中的内容太多".into());
            }
            let nb = n.next_page_box.filter(|nb| nb.iter().all(|v| v.is_finite()) && nb[2] - nb[0] >= 1.0 && nb[3] - nb[1] >= 1.0).unwrap_or(b);
            let next = merge_rects(next, nb);
            (merge_rects(&n.rects, b), Some(text), if next.is_empty() { json!({}) } else { json!({ "nextPageRects": next }) })
        }
        "note" | "text" => {
            if n.rects.len() != 1 {
                return Err(if n.kind == "note" { "便签只能放在一个位置" } else { "文本框只能放在一个位置" }.into());
            }
            let t = n.text.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
            if let Some(t) = &t {
                check_text_len(t)?;
            }
            let extra = if n.kind == "text" { json!({ "fontSize": round3(n.font_size.filter(|f| f.is_finite() && *f >= 4.0).unwrap_or(12.0).min(96.0)) }) } else { json!({}) };
            (merge_rects(&n.rects, b), if n.kind == "text" { t } else { None }, extra)
        }
        "ink" => {
            let paths: Vec<Vec<f64>> = n
                .paths
                .clone()
                .unwrap_or_default()
                .into_iter()
                .map(|p| p.into_iter().filter(|v| v.is_finite()).map(round3).collect::<Vec<_>>())
                .filter(|p| p.len() >= 4 && p.len() % 2 == 0)
                .collect();
            if paths.is_empty() || paths.iter().map(Vec::len).sum::<usize>() > MAX_RECTS * 4 {
                return Err("手绘没有笔画".into());
            }
            (vec![bbox(&paths)], None, json!({ "paths": paths, "width": width.unwrap_or(2.0) }))
        }
        "shape" => {
            let shape = n.shape.as_deref().filter(|s| SHAPES.contains(s)).ok_or("形状只能是矩形、椭圆、直线、箭头")?;
            let mut extra = json!({ "shape": shape, "width": width.unwrap_or(2.0) });
            if matches!(shape, "line" | "arrow") {
                let p = n.points.filter(|p| p.iter().all(|v| v.is_finite())).ok_or("直线要有起点和终点")?;
                extra["points"] = json!(p.map(round3));
            }
            let r = n.rects.first().map(|r| [r[0].min(r[2]), r[1].min(r[3]), r[0].max(r[2]), r[1].max(r[3])].map(round3)).ok_or("形状要有位置")?;
            (vec![r], None, extra)
        }
        other => return Err(format!("不支持新建这种标注：{other}")),
    };
    if rects.is_empty() {
        return Err("选中的位置不在页面上".into());
    }
    let color = clean_color(n.color.as_deref())?;
    let comment = clean_comment(n.comment.as_deref())?;
    let label = n.page_label.as_deref().map(str::trim).filter(|l| !l.is_empty() && l.chars().count() <= 50).map(str::to_string);
    let top_edge = rects.iter().map(|r| r[3]).fold(f64::MIN, f64::max);
    let key = sort_key(n.page_index, n.char_offset.unwrap_or(0), b[3] - top_edge);
    let mut position = json!({ "pageIndex": n.page_index });
    if n.kind != "ink" {
        position["rects"] = json!(rects);
    }
    if let (Some(p), Some(e)) = (position.as_object_mut(), extra.as_object()) {
        p.extend(e.clone());
    }
    let now = text::now_iso();
    let tx = Tx::begin(c)?;
    tx.execute(
        "INSERT INTO annotations (uid, attachment_id, kind, page_index, page_label, position, sort_key, text, comment, color, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)",
        params![new_uid()?, n.attachment_id, n.kind, n.page_index, label, position.to_string(), key, text, comment, color, now],
    )
    .map_err(err)?;
    let id = tx.last_insert_rowid();
    tx.commit()?;
    Ok((annotation_get(c, id)?, vec![DocRef::attachment(n.attachment_id)]))
}

/// 几笔手绘的外框 [x1, y1, x2, y2]
fn bbox(paths: &[Vec<f64>]) -> [f64; 4] {
    let (mut a, mut b, mut c, mut d) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for p in paths {
        for xy in p.chunks(2) {
            a = a.min(xy[0]);
            b = b.min(xy[1]);
            c = c.max(xy[0]);
            d = d.max(xy[1]);
        }
    }
    [a, b, c, d]
}

/// 位置整体挪 (dx, dy)：rects、paths、points 里的坐标都挪（x、y 交替）
fn shift_position(position: &Value, dx: f64, dy: f64) -> Value {
    let mut p = position.clone();
    let mv = |v: &mut Value| {
        if let Some(a) = v.as_array_mut() {
            for (i, x) in a.iter_mut().enumerate() {
                if let Some(n) = x.as_f64() {
                    *x = json!(round3(n + if i % 2 == 1 { dy } else { dx }));
                }
            }
        }
    };
    for key in ["rects", "paths"] {
        if let Some(list) = p.get_mut(key).and_then(Value::as_array_mut) {
            for v in list {
                mv(v);
            }
        }
    }
    if let Some(pt) = p.get_mut("points") {
        mv(pt);
    }
    p
}

/// 拉了大小：换掉位置里的框、线、笔画（别的键不动）。文字标注跟着字、便签是图标，不能拉
fn reshape_position(kind: &str, position: &Value, r: &Reshaped) -> Result<Value, String> {
    let ok = |v: &[f64]| v.iter().all(|x| x.is_finite() && x.abs() < 100_000.0);
    let norm = |q: [f64; 4]| [q[0].min(q[2]), q[1].min(q[3]), q[0].max(q[2]), q[1].max(q[3])].map(round3);
    let mut p = position.clone();
    let obj = p.as_object_mut().ok_or("这条标注的位置坏了")?;
    let shape = obj.get("shape").and_then(Value::as_str).unwrap_or("rectangle").to_string();
    match kind {
        "text" | "shape" => {
            let [q] = r.rects.as_slice() else { return Err("拉大小要给一个框".into()) };
            if !ok(q) {
                return Err("位置不对".into());
            }
            let q = norm(*q);
            if q[2] - q[0] < 1.0 || q[3] - q[1] < 1.0 {
                return Err("框太小了".into());
            }
            obj.insert("rects".into(), json!([q]));
            if kind == "shape" && matches!(shape.as_str(), "line" | "arrow") {
                let pt = r.points.filter(|pt| ok(pt)).ok_or("直线要有起点和终点")?;
                obj.insert("points".into(), json!(pt.map(round3)));
            }
        }
        "ink" => {
            let old: Vec<usize> = obj.get("paths").and_then(Value::as_array).into_iter().flatten().map(|a| a.as_array().map_or(0, Vec::len)).collect();
            let paths = r.paths.as_ref().ok_or("手绘要给笔画")?;
            if paths.len() != old.len() || paths.iter().zip(&old).any(|(a, n)| a.len() != *n || !ok(a)) {
                return Err("手绘的笔画对不上，请刷新".into());
            }
            obj.insert("paths".into(), json!(paths.iter().map(|a| a.iter().copied().map(round3).collect::<Vec<_>>()).collect::<Vec<_>>()));
        }
        "highlight" | "underline" | "strikeout" => return Err("文字标注跟着字，不能拉大小".into()),
        _ => return Err("这种标注不能拉大小".into()),
    }
    Ok(p)
}

/// 这些标注都在、没删、能改；返回它们所在的附件（去重）
fn editable_targets(c: &Connection, ids: &[i64], deleted: bool) -> Result<Vec<i64>, String> {
    if ids.is_empty() {
        return Err("没有选中标注".into());
    }
    let mut atts = Vec::new();
    for &id in ids {
        let row: Option<(i64, bool, Option<String>)> = c
            .query_row("SELECT attachment_id, is_external, deleted_at FROM annotations WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()
            .map_err(err)?;
        let (att, external, del) = row.ok_or("找不到这条标注，可能已被删除，请刷新")?;
        if del.is_some() != deleted {
            return Err(if deleted { "这条标注没有被删除" } else { "这条标注已经删除了" }.into());
        }
        if external {
            return Err("这条标注来自 PDF 文件本身，不能修改".into());
        }
        if let Some(why) = trash_reason(c, att)? {
            return Err(why);
        }
        if !atts.contains(&att) {
            atts.push(att);
        }
    }
    Ok(atts)
}

/// 改颜色 / 评论 / 摘录文字（只改传了的）
pub fn annotation_update(c: &Connection, id: i64, p: &AnnotationPatch) -> Result<(Annotation, Vec<DocRef>), String> {
    let atts = editable_targets(c, &[id], false)?;
    let tx = Tx::begin(c)?;
    let now = text::now_iso();
    if let Some(color) = &p.color {
        tx.execute("UPDATE annotations SET color = ?1 WHERE id = ?2", params![clean_color(Some(color))?, id]).map_err(err)?;
    }
    if let Some(comment) = &p.comment {
        tx.execute("UPDATE annotations SET comment = ?1 WHERE id = ?2", params![clean_comment(Some(comment))?, id]).map_err(err)?;
    }
    if let Some(t) = &p.text {
        let t = t.trim();
        check_text_len(t)?;
        tx.execute("UPDATE annotations SET text = ?1 WHERE id = ?2", params![Some(t).filter(|t| !t.is_empty()), id]).map_err(err)?;
    }
    if let Some([dx, dy]) = p.moved.filter(|m| m.iter().all(|v| v.is_finite() && v.abs() < 10_000.0)) {
        let (kind, position): (String, String) = tx.query_row("SELECT kind, position FROM annotations WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
        if matches!(kind.as_str(), "highlight" | "underline" | "strikeout") {
            return Err("文字标注跟着字，不能挪".into());
        }
        let moved = shift_position(&serde_json::from_str(&position).unwrap_or(Value::Null), dx, dy);
        tx.execute("UPDATE annotations SET position = ?1 WHERE id = ?2", params![moved.to_string(), id]).map_err(err)?;
    }
    if let Some(r) = &p.reshaped {
        let (kind, position): (String, String) = tx.query_row("SELECT kind, position FROM annotations WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
        let next = reshape_position(&kind, &serde_json::from_str(&position).unwrap_or(Value::Null), r)?;
        tx.execute("UPDATE annotations SET position = ?1 WHERE id = ?2", params![next.to_string(), id]).map_err(err)?;
    }
    tx.execute("UPDATE annotations SET updated_at = ?1 WHERE id = ?2", params![now, id]).map_err(err)?;
    tx.commit()?;
    Ok((annotation_get(c, id)?, atts.into_iter().map(DocRef::attachment).collect()))
}

/// 删除（写 deleted_at，可用 `annotations_restore` 撤销）
pub fn annotations_delete(c: &Connection, ids: &[i64]) -> Result<Vec<DocRef>, String> {
    set_deleted(c, ids, false)
}

/// 撤销删除
pub fn annotations_restore(c: &Connection, ids: &[i64]) -> Result<Vec<DocRef>, String> {
    set_deleted(c, ids, true)
}

fn set_deleted(c: &Connection, ids: &[i64], restoring: bool) -> Result<Vec<DocRef>, String> {
    let atts = editable_targets(c, ids, restoring)?;
    let tx = Tx::begin(c)?;
    let now = text::now_iso();
    for &id in ids {
        if restoring {
            tx.execute("UPDATE annotations SET deleted_at = NULL, updated_at = ?1 WHERE id = ?2", params![now, id]).map_err(err)?;
        } else {
            tx.execute("UPDATE annotations SET deleted_at = ?1, updated_at = ?1 WHERE id = ?2", params![now, id]).map_err(err)?;
        }
    }
    tx.commit()?;
    Ok(atts.into_iter().map(DocRef::attachment).collect())
}

pub mod ai;
pub mod commands;
pub mod copy;
pub mod export;
pub mod find;
pub mod signatures;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_ai;
