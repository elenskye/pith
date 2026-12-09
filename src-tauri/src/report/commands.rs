//! 报告页、导出和可信度名单的命令。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use research_engine::trust::{ProducerKind, Tier, TrustTable};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use crate::AppHandle;
use tauri::State;

use super::{render, word};
use crate::AppState;

/// 可信度名单存在这个设置里（沿用事实调查的键和 `TrustTable`；只存和默认不同的几项）
pub const TRUST_KEY: &str = "research.settings";

/// 站主的名单（没改过就是默认的）
pub fn trust_in(c: &Connection) -> TrustTable {
    crate::metadata::setting(c, TRUST_KEY)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| serde_json::from_value::<TrustTable>(v.get("trust")?.clone()).ok())
        .unwrap_or_default()
}

/// 改一类的等级（`None` = 改回默认）。设置里别的键原样留着
pub fn trust_put(c: &Connection, producer: &str, tier: Option<Tier>) -> Result<TrustTable, String> {
    let kind = ProducerKind::ALL.into_iter().find(|k| k.key() == producer.trim()).ok_or_else(|| format!("不认识的来源类型：{producer}"))?;
    let mut all: Value = crate::metadata::setting(c, TRUST_KEY)?.and_then(|s| serde_json::from_str(&s).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    let mut table = trust_in(c);
    match tier {
        Some(t) => {
            table.tiers.insert(kind, t);
        }
        None => {
            table.tiers.remove(&kind);
        }
    }
    // 和默认一样的不存
    let default = TrustTable::default();
    table.tiers.retain(|k, t| default.tier(*k) != *t);
    all["trust"] = serde_json::to_value(&table).map_err(|e| e.to_string())?;
    crate::metadata::put_setting(c, TRUST_KEY, Some(&all.to_string()))?;
    Ok(table)
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustRow {
    pub producer: String,
    pub label: String,
    pub hint: String,
    pub tier: Tier,
    pub default: Tier,
}

pub fn trust_rows(t: &TrustTable) -> Vec<TrustRow> {
    let d = TrustTable::default();
    ProducerKind::ALL.into_iter().map(|k| TrustRow { producer: k.key().into(), label: k.label().into(), hint: k.hint().into(), tier: t.tier(k), default: d.tier(k) }).collect()
}

/// 导出的文件名：「标题（第 N 版）.ext」，重名的后面加 2、3……
pub fn export_path(dir: &Path, title: &str, version: i64, ext: &str) -> PathBuf {
    let base: String = title.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '？') || c.is_control() { ' ' } else { c }).take(40).collect();
    let base = base.split_whitespace().collect::<Vec<_>>().join(" ");
    let base = if base.is_empty() { "调查报告".to_string() } else { base };
    let name = |n: u32| if n == 1 { format!("{base}（第 {version} 版）.{ext}") } else { format!("{base}（第 {version} 版 {n}）.{ext}") };
    let mut n = 1;
    while dir.join(name(n)).exists() {
        n += 1;
    }
    dir.join(name(n))
}

/// 前端画好的一张图（报告页同一个函数画的 SVG 转成的 PNG）：图那一块的 id、base64 的 PNG、在页面上的宽高（CSS 像素）
#[derive(Clone, Debug, Deserialize)]
pub struct FigurePng {
    pub id: String,
    pub png: String,
    pub width: f64,
    pub height: f64,
}

/// 收下前端交来的图：只认 PNG、宽高是正数的，按 id 放好（像素 → 磅：× 0.75）
pub fn pictures(list: &[FigurePng]) -> Result<BTreeMap<String, word::Picture>, String> {
    let mut out = BTreeMap::new();
    for f in list {
        let b64 = f.png.trim();
        let b64 = b64.strip_prefix("data:image/png;base64,").unwrap_or(b64);
        let png = crate::web::claude::base64_decode(b64).filter(|b| b.starts_with(b"\x89PNG\r\n\x1a\n")).ok_or("图没有转成 PNG。")?;
        if !(f.width.is_finite() && f.height.is_finite() && f.width > 0.0 && f.height > 0.0) {
            return Err("图的大小不对。".into());
        }
        out.insert(f.id.clone(), word::Picture { png, width_pt: f.width * 0.75, height_pt: f.height * 0.75 });
    }
    Ok(out)
}

/// 导出的字节：markdown、docx（`pictures` 是 Word 里放的图，没有的只写图题）
pub fn export_bytes(v: &render::View, format: &str, pictures: &BTreeMap<String, word::Picture>) -> Result<(Vec<u8>, &'static str), String> {
    match format {
        "markdown" | "md" => Ok((render::markdown(v).into_bytes(), "md")),
        "docx" | "word" => Ok((word::docx(&render::document(v), "短答", None, pictures)?, "docx")),
        other => Err(format!("不认识的格式：{other}（markdown、docx）。")),
    }
}

fn folder(dir: &str) -> Result<PathBuf, String> {
    let dir = PathBuf::from(dir);
    if !dir.is_dir() {
        return Err("选的不是一个文件夹。".into());
    }
    Ok(dir)
}

fn write(path: &Path, bytes: &[u8]) -> Result<String, String> {
    std::fs::write(path, bytes).map_err(|e| format!("写不了 {}：{e}", path.display()))?;
    Ok(path.display().to_string())
}

fn uid_of(c: &Connection, uid: &str) -> Result<String, String> {
    super::store::find(c, uid)?.ok_or_else(|| "这份报告不存在了。".to_string())
}

/// `@` 里列的报告：新的在前
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReportRow {
    pub uid: String,
    pub title: String,
    pub conversation: Option<String>,
    pub updated_at: String,
}

pub fn list(c: &Connection) -> Result<Vec<ReportRow>, String> {
    let mut st = c.prepare("SELECT uid, title, conversation, updated_at FROM reports ORDER BY updated_at DESC, uid").map_err(crate::common::err)?;
    st.query_map([], |r| Ok(ReportRow { uid: r.get(0)?, title: r.get(1)?, conversation: r.get(2)?, updated_at: r.get(3)? }))
        .map_err(crate::common::err)?
        .collect::<Result<_, _>>()
        .map_err(crate::common::err)
}

#[tauri::command(async)]
pub fn report_list(state: State<AppState>) -> Result<Vec<ReportRow>, String> {
    state.with_db(|c| list(c))
}

#[tauri::command(async)]
pub fn report_get(state: State<AppState>, uid: String, version: Option<i64>) -> Result<render::View, String> {
    state.with_db(|c| render::view(c, &uid_of(c, &uid)?, version))
}

/// 导出 Markdown、Word；Word 带前端画好的图（`figures`，没交的只写图题）
#[tauri::command(async)]
pub fn report_export(state: State<AppState>, uid: String, version: Option<i64>, format: String, dir: String, figures: Option<Vec<FigurePng>>) -> Result<String, String> {
    let dir = folder(&dir)?;
    let pictures = pictures(figures.as_deref().unwrap_or_default())?;
    let v = state.with_db(|c| render::view(c, &uid_of(c, &uid)?, version))?;
    let (bytes, ext) = export_bytes(&v, format.trim(), &pictures)?;
    write(&export_path(&dir, &v.title, v.version, ext), &bytes)
}

/// 前端拼好的单文件 HTML（图和报告页是同一个函数画的）
#[tauri::command(async)]
pub fn report_save_html(state: State<AppState>, uid: String, version: Option<i64>, html: String, dir: String) -> Result<String, String> {
    let dir = folder(&dir)?;
    if html.trim().is_empty() {
        return Err("没有要存的内容。".into());
    }
    let v = state.with_db(|c| super::store::version(c, &uid_of(c, &uid)?, version).map(|x| (x.doc.title, x.version)))?;
    write(&export_path(&dir, &v.0, v.1, "html"), html.as_bytes())
}

/// 在访达中显示导出的报告（只认这三种扩展名、存在的文件）
#[tauri::command(async)]
pub fn report_reveal(app: AppHandle, path: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let p = Path::new(&path);
    let ok = p.is_file() && p.extension().and_then(|e| e.to_str()).is_some_and(|e| ["md", "html", "docx"].contains(&e));
    if !ok {
        return Err("找不到这个报告文件。".into());
    }
    app.opener().reveal_item_in_dir(p).map_err(|e| format!("无法打开访达：{e}"))
}

#[tauri::command(async)]
pub fn research_trust(state: State<AppState>) -> Result<Vec<TrustRow>, String> {
    state.with_db(|c| Ok(trust_rows(&trust_in(c))))
}

#[tauri::command(async)]
pub fn research_trust_set(state: State<AppState>, producer: String, tier: Option<Tier>) -> Result<Vec<TrustRow>, String> {
    state.with_db(|c| trust_put(c, &producer, tier).map(|t| trust_rows(&t)))
}
