//! 导出带标注的 PDF（1.2.0 第 4 期，`decisions/0042`）：库里的标注换成 engine-pdf 的 `Plan.add`，
//! 交给引擎的 `edit::apply` 另存一份。PDF 原文件永远不动；来自 PDF 文件本身的标注（`is_external`）本来就在文件里，不重复加。
//!
//! 位置都是 Zotero 的格式（PDF 坐标）：文字标注一行一个框 → 一行一个四边形；便签、文本框、形状是一个框；手绘是几笔。
//! 删除线、形状是 Pith 自己的种类，同样换得过去。Zotero 的「图片」标注（框出一块）导出成一个矩形框。

use engine_pdf::edit::{Color, Mark, MarkKind, Plan, Point, Quad, Rect, Save, Shape, Stroke};
use serde_json::Value;

use super::Annotation;

/// `#rrggbb` → 引擎的颜色（不透明）；认不出用 Zotero 黄
pub fn color(hex: Option<&str>) -> Color {
    let h = hex.unwrap_or(super::DEFAULT_COLOR).trim_start_matches('#');
    let part = |i: usize| h.get(i..i + 2).and_then(|x| u8::from_str_radix(x, 16).ok()).map_or(0.0, |v| f64::from(v) / 255.0);
    if h.len() == 6 { Color { red: part(0), green: part(2), blue: part(4), alpha: 1.0 } } else { Color { red: 1.0, green: 0.83, blue: 0.0, alpha: 1.0 } }
}

fn rects(position: &Value) -> Vec<[f64; 4]> {
    position.get("rects").and_then(Value::as_array).into_iter().flatten().filter_map(|r| {
        let a: Vec<f64> = r.as_array()?.iter().filter_map(Value::as_f64).collect();
        (a.len() == 4).then(|| [a[0].min(a[2]), a[1].min(a[3]), a[0].max(a[2]), a[1].max(a[3])])
    }).collect()
}

fn rect(r: [f64; 4]) -> Rect {
    Rect { x: r[0], y: r[1], width: r[2] - r[0], height: r[3] - r[1] }
}

fn union(rs: &[[f64; 4]]) -> [f64; 4] {
    rs.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |a, r| [a[0].min(r[0]), a[1].min(r[1]), a[2].max(r[2]), a[3].max(r[3])])
}

fn quad(r: [f64; 4]) -> Quad {
    Quad { top_left: Point { x: r[0], y: r[3] }, top_right: Point { x: r[2], y: r[3] }, bottom_left: Point { x: r[0], y: r[1] }, bottom_right: Point { x: r[2], y: r[1] } }
}

fn pad(r: [f64; 4], n: f64) -> [f64; 4] {
    [r[0] - n, r[1] - n, r[2] + n, r[3] + n]
}

/// 一条标注 → 引擎的一项；位置坏了、来自 PDF 文件本身的：None
pub fn mark(a: &Annotation) -> Option<Mark> {
    if a.is_external || a.page_index < 0 {
        return None;
    }
    let p = &a.position;
    let c = color(a.color.as_deref());
    let page = u32::try_from(a.page_index + 1).ok()?;
    let width = p.get("width").and_then(Value::as_f64).filter(|w| *w > 0.0).unwrap_or(2.0);
    let stroke = Stroke { width, color: c };
    let rs = rects(p);
    let contents = a.comment.clone().filter(|t| !t.trim().is_empty());
    let (r, kind) = match a.kind.as_str() {
        "highlight" | "underline" | "strikeout" => {
            if rs.is_empty() {
                return None;
            }
            let quads = rs.iter().copied().map(quad).collect();
            let kind = match a.kind.as_str() {
                "highlight" => MarkKind::Highlight { quads, color: c },
                "underline" => MarkKind::Underline { quads, color: c },
                _ => MarkKind::Strikeout { quads, color: c },
            };
            (union(&rs), kind)
        }
        "note" => (*rs.first()?, MarkKind::Note { color: c }),
        "text" => {
            let size = p.get("fontSize").and_then(Value::as_f64).filter(|f| *f > 0.0).unwrap_or(12.0);
            (*rs.first()?, MarkKind::TextBox { text: a.text.clone().unwrap_or_default(), font_size: size, color: c, border: None })
        }
        "ink" => {
            let strokes: Vec<Vec<Point>> = p
                .get("paths")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|path| {
                    let v: Vec<f64> = path.as_array()?.iter().filter_map(Value::as_f64).collect();
                    let pts: Vec<Point> = v.as_chunks::<2>().0.iter().map(|&[x, y]| Point { x, y }).collect();
                    (pts.len() >= 2).then_some(pts)
                })
                .collect();
            if strokes.is_empty() {
                return None;
            }
            let all: Vec<[f64; 4]> = strokes.iter().flatten().map(|q| [q.x, q.y, q.x, q.y]).collect();
            (pad(union(&all), width), MarkKind::Ink { strokes, stroke })
        }
        "shape" | "image" => {
            let r0 = *rs.first()?;
            let shape = match p.get("shape").and_then(Value::as_str).unwrap_or("rectangle") {
                "ellipse" => Shape::Ellipse,
                s @ ("line" | "arrow") => {
                    let v: Vec<f64> = p.get("points").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_f64).collect();
                    if v.len() != 4 {
                        return None;
                    }
                    let (start, end) = (Point { x: v[0], y: v[1] }, Point { x: v[2], y: v[3] });
                    if s == "line" { Shape::Line { start, end } } else { Shape::Arrow { start, end } }
                }
                _ => Shape::Rectangle,
            };
            // 直线、箭头的框留出画箭头的地方
            let r = if matches!(shape, Shape::Line { .. } | Shape::Arrow { .. }) { pad(r0, width.max(8.0)) } else { r0 };
            (r, MarkKind::Shape { shape, stroke, fill: None })
        }
        _ => return None,
    };
    if !(r[2] > r[0] && r[3] > r[1]) {
        return None;
    }
    Some(Mark { source: 0, page, rect: rect(r), author: a.author_name.clone(), contents, kind })
}

/// 一条标注 → 引擎的几项：跨到下一页的文字标注（Zotero 的 `nextPageRects`）在下一页上再一项
pub fn marks(a: &Annotation) -> Vec<Mark> {
    let Some(first) = mark(a) else { return Vec::new() };
    let mut out = vec![first];
    if let Some(next) = a.position.get("nextPageRects").filter(|_| matches!(a.kind.as_str(), "highlight" | "underline" | "strikeout")) {
        let mut b = a.clone();
        b.page_index += 1;
        b.position = serde_json::json!({ "pageIndex": b.page_index, "rects": next });
        out.extend(mark(&b));
    }
    out
}

/// 把这些标注加进 PDF，交回新文件的字节。几条加不进去（位置坏了）不挡别的；交回（字节, 加进去的条数）
pub fn annotated(bytes: &[u8], list: &[Annotation], password: Option<&zeroize::Zeroizing<String>>) -> Result<(Vec<u8>, usize), String> {
    let doc = super::copy::open(bytes, password)?;
    if doc.info().encrypted {
        return Err("这份 PDF 有密码：先在「⋯」里「去掉密码」存一份，再从那一份导出带标注的副本。".into());
    }
    let total = doc.page_count();
    let add: Vec<Mark> = list.iter().flat_map(marks).filter(|m| m.page <= total).collect();
    let n = add.len();
    let plan = Plan { add, ..Default::default() };
    let out = engine_pdf::edit::apply(&doc, &[], &plan, &Save::default(), &engine_pdf::Cancel::new()).map_err(|e| format!("导出失败：{e}"))?;
    Ok((out, n))
}
