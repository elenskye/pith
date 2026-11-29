//! 签名（1.2.0 第 5 期，`decisions/0042`）：签过的存在 Pith 里，下次点一下就能再签。
//! 三种：打的字（`text`）、手写（`draw`，几笔的点）、图片（`image`，data URL）。放进 PDF 时交给 engine-pdf
//! 套件的 `insertSignature`，签好的另存成新附件（`reader::copy`）。

use crate::common::err;
use crate::text;
use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::Value;

/// 最多存几个（再多就请站主删几个）
pub const MAX: i64 = 24;
/// 一个签名的数据上限（图片的 data URL 占大头）
const MAX_BYTES: usize = 2_000_000;

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Signature {
    pub id: i64,
    pub kind: String,
    pub data: Value,
    pub created_at: String,
    pub used_at: Option<String>,
}

/// 最近用过的在前
pub fn list(c: &Connection) -> Result<Vec<Signature>, String> {
    let mut st = c
        .prepare("SELECT id, kind, data, created_at, used_at FROM signatures ORDER BY COALESCE(used_at, created_at) DESC, id DESC")
        .map_err(err)?;
    st.query_map([], |r| {
        Ok(Signature {
            id: r.get(0)?,
            kind: r.get(1)?,
            data: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or(Value::Null),
            created_at: r.get(3)?,
            used_at: r.get(4)?,
        })
    })
    .map_err(err)?
    .collect::<Result<_, _>>()
    .map_err(err)
}

fn num(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite() && *x > 0.0)
}

/// 只留认识的键，检查过的才存
fn clean(kind: &str, data: &Value) -> Result<Value, String> {
    match kind {
        "text" => {
            let t = data.get("text").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).ok_or("签名的字是空的")?;
            if t.chars().count() > 80 {
                return Err("签名的字太长（最多 80 个字）".into());
            }
            let font = data.get("fontFamily").and_then(Value::as_str).filter(|f| !f.is_empty() && f.len() < 80);
            Ok(serde_json::json!({ "text": t, "fontFamily": font }))
        }
        "draw" => {
            let strokes = data.get("strokes").and_then(Value::as_array).ok_or("手写的签名没有笔画")?;
            let mut out = Vec::new();
            for s in strokes {
                let pts: Vec<Value> = s
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|p| {
                        let (x, y) = (p.get("x")?.as_f64()?, p.get("y")?.as_f64()?);
                        (x.is_finite() && y.is_finite()).then(|| serde_json::json!({ "x": (x * 10.0).round() / 10.0, "y": (y * 10.0).round() / 10.0 }))
                    })
                    .collect();
                if !pts.is_empty() {
                    out.push(Value::Array(pts));
                }
            }
            if out.is_empty() {
                return Err("手写的签名没有笔画".into());
            }
            let (w, h) = (num(data, "width").ok_or("手写板的大小不对")?, num(data, "height").ok_or("手写板的大小不对")?);
            let thickness = num(data, "thickness").unwrap_or(2.0).min(20.0);
            Ok(serde_json::json!({ "strokes": out, "width": w, "height": h, "thickness": thickness }))
        }
        "image" => {
            let url = data.get("dataUrl").and_then(Value::as_str).unwrap_or("");
            if !(url.starts_with("data:image/png;base64,") || url.starts_with("data:image/jpeg;base64,")) {
                return Err("签名图片只能是 PNG 或 JPEG".into());
            }
            Ok(serde_json::json!({ "dataUrl": url }))
        }
        _ => Err(format!("不认识的签名：{kind}")),
    }
}

/// 存一个签名；一模一样的已经有了就只记一下用过
pub fn add(c: &Connection, kind: &str, data: &Value) -> Result<Signature, String> {
    let data = clean(kind, data)?;
    let s = data.to_string();
    if s.len() > MAX_BYTES {
        return Err("签名图片太大（超过 2 MB），换一张小一点的".into());
    }
    let now = text::now_iso();
    let same: Option<i64> = c.query_row("SELECT id FROM signatures WHERE kind = ?1 AND data = ?2", params![kind, s], |r| r.get(0)).ok();
    let id = match same {
        Some(id) => {
            c.execute("UPDATE signatures SET used_at = ?1 WHERE id = ?2", params![now, id]).map_err(err)?;
            id
        }
        None => {
            let n: i64 = c.query_row("SELECT COUNT(*) FROM signatures", [], |r| r.get(0)).map_err(err)?;
            if n >= MAX {
                return Err(format!("最多存 {MAX} 个签名，先删掉几个不用的"));
            }
            c.execute("INSERT INTO signatures (kind, data, created_at, used_at) VALUES (?1, ?2, ?3, ?3)", params![kind, s, now]).map_err(err)?;
            c.last_insert_rowid()
        }
    };
    list(c)?.into_iter().find(|x| x.id == id).ok_or_else(|| "存签名失败".into())
}

/// 用了一次（排到前面）
pub fn used(c: &Connection, id: i64) -> Result<(), String> {
    let n = c.execute("UPDATE signatures SET used_at = ?1 WHERE id = ?2", params![text::now_iso(), id]).map_err(err)?;
    if n == 0 { Err("找不到这个签名".into()) } else { Ok(()) }
}

pub fn delete(c: &Connection, id: i64) -> Result<(), String> {
    c.execute("DELETE FROM signatures WHERE id = ?1", [id]).map_err(err)?;
    Ok(())
}
