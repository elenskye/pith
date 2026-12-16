//! 文本层的 Tauri 命令（`concept_*`）和它们用到的设置、密钥。
//!
//! - 解析成文本：`concept_text_prepare`（EPUB 直接解析出结构预览；PDF 先算页数和费用）→（PDF：`concept_pdf_convert` 走 Mathpix 或本机取文字）
//!   →（可选 `concept_text_renumber` 换段落号写法）→ `concept_text_save`（先做「导入前」备份；译本连上原著并对齐）。
//!   附件已经解析过的：确认后走 `concept_text_reparse`（就地换掉文本、重新对齐，见 `concept::reparse`），不存第二份。
//! - 读书：`concept_text_get`（各章、译本、对齐）、`concept_unit_get`（一章的段落和对齐的译本那一章）。
//! - 只有「应用程序」里用正式数据目录的 Pith 用真的 Mathpix 和钥匙串；开发版、测试、指定了数据目录的打包版
//!   用引擎的模拟服务（不联网、不花钱），`PITH_REAL_MODEL=1` 可以显式改用真接口。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use concept_engine::align::{self, Alignment};
use concept_engine::mathpix as text_mathpix;
use concept_engine::text::{self, Numbering, Preview, Role, Text, UnitKind};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use tauri::{Manager, State};

use super::{reparse, store};
use crate::agent::secret::ApiKey;
use crate::agent::usage::Ledger;
use crate::agent::{self as format_agent, AgentState};
use crate::common::{err, new_uid};
use crate::gateway::keys::KeyState;
use crate::gateway::port_meter::Meter;
use crate::{AppState, library, text as apptext};

/// 设置键沿用 1.x 的名字（以前和概念研究的设置存在一起，别的字段读的时候不认）
const SETTINGS_KEY: &str = "concept.settings";

// ---------- 设置 ----------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// PDF 超过这么多页提示改用 EPUB
    pub pdf_page_limit: u32,
    pub mathpix_base: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { pdf_page_limit: 60, mathpix_base: None }
    }
}

impl Settings {
    pub fn check(&self) -> Result<(), String> {
        if !(1..=2000).contains(&self.pdf_page_limit) {
            return Err("PDF 页数上限要在 1 到 2000 之间。".into());
        }
        if let Some(b) = &self.mathpix_base {
            let b = b.trim();
            if !b.is_empty() && (!b.starts_with("https://") || b.len() > 200 || b.chars().any(char::is_whitespace)) {
                return Err("接口地址要以 https:// 开头。".into());
            }
        }
        Ok(())
    }
}

fn settings(state: &AppState) -> Settings {
    format_agent::setting(state, SETTINGS_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

fn mock_mode() -> bool {
    !format_agent::use_real_model()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    settings: Settings,
    mathpix_page_usd: f64,
}

fn settings_view(state: &AppState) -> SettingsView {
    SettingsView { settings: settings(state), mathpix_page_usd: crate::pdf::mathpix::PAGE_USD }
}

#[tauri::command(async)]
pub fn concept_text_settings(state: State<AppState>) -> SettingsView {
    settings_view(&state)
}

#[tauri::command(async)]
pub fn concept_text_settings_set(state: State<AppState>, settings: Settings) -> Result<SettingsView, String> {
    settings.check()?;
    let json = serde_json::to_string(&settings).map_err(|e| e.to_string())?;
    state.with_db(|c| crate::metadata::put_setting(c, SETTINGS_KEY, Some(&json)))?;
    Ok(settings_view(&state))
}

// ---------- 状态 ----------

enum Ticket {
    /// 解析好的文本，等用户确认后存
    Text { text: Box<Text>, attachment_id: i64, item_id: Option<i64>, sha256: String, meta: store::Meta },
    /// PDF：算好了页数，等用户确认转换
    Pdf { attachment_id: i64, pages: u32 },
}

pub struct ConceptState {
    /// 正在转一份 PDF（Mathpix 花钱，一次只转一份）
    converting: AtomicBool,
    next_ticket: AtomicU64,
    tickets: Mutex<HashMap<u64, Ticket>>,
}

impl Default for ConceptState {
    fn default() -> Self {
        ConceptState { converting: AtomicBool::new(false), next_ticket: AtomicU64::new(1), tickets: Mutex::new(HashMap::new()) }
    }
}

impl ConceptState {
    fn ticket(&self, t: Ticket) -> u64 {
        let id = self.next_ticket.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut m) = self.tickets.lock() {
            if m.len() >= 8
                && let Some(oldest) = m.keys().min().copied()
            {
                m.remove(&oldest);
            }
            m.insert(id, t);
        }
        id
    }

    fn take(&self, id: u64) -> Result<Ticket, String> {
        self.tickets.lock().ok().and_then(|mut m| m.remove(&id)).ok_or_else(|| "这次确认已经过期，请重新确认。".to_string())
    }

    fn put_back(&self, id: u64, t: Ticket) {
        if let Ok(mut m) = self.tickets.lock() {
            m.insert(id, t);
        }
    }
}

/// 转 PDF 期间占着；放下时（含出错）自动让出
struct Converting<'a>(&'a ConceptState);

impl<'a> Converting<'a> {
    fn claim(s: &'a ConceptState) -> Result<Self, String> {
        if s.converting.swap(true, Ordering::SeqCst) {
            return Err("上一份 PDF 还在转。等它转完再试。".into());
        }
        Ok(Converting(s))
    }
}

impl Drop for Converting<'_> {
    fn drop(&mut self) {
        self.0.converting.store(false, Ordering::SeqCst);
    }
}

pub fn manage(app: &crate::App) {
    app.manage(ConceptState::default());
}

// ---------- 界面用的数据 ----------

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextSummary {
    uid: String,
    title: String,
    language: String,
    format: String,
    item_id: Option<i64>,
    item_title: Option<String>,
    attachment_id: Option<i64>,
    numbering: String,
    page_source: String,
    has_pages: bool,
    original_uid: Option<String>,
    translation_uid: Option<String>,
    converter: Option<String>,
    warnings: Vec<String>,
}

fn summaries(c: &Connection) -> Result<Vec<TextSummary>, String> {
    let rows = store::texts_list(c)?;
    let mut out = Vec::new();
    for r in &rows {
        let item_title: Option<String> = match r.item_id {
            Some(id) => c.query_row("SELECT title FROM items WHERE id = ?1", [id], |x| x.get(0)).ok().flatten(),
            None => None,
        };
        let translation_uid = rows.iter().rev().find(|x| x.original_uid.as_deref() == Some(r.uid.as_str())).map(|x| x.uid.clone());
        out.push(TextSummary {
            uid: r.uid.clone(),
            title: r.title.clone(),
            language: r.language.clone(),
            format: r.format.clone(),
            item_id: r.item_id,
            item_title,
            attachment_id: r.attachment_id,
            numbering: r.numbering.clone(),
            page_source: r.page_source.clone(),
            has_pages: r.page_source != "none",
            original_uid: r.original_uid.clone(),
            translation_uid,
            converter: r.meta.converter.clone(),
            warnings: r.meta.warnings.clone(),
        });
    }
    Ok(out)
}

fn summary(c: &Connection, uid: &str) -> Result<TextSummary, String> {
    summaries(c)?.into_iter().find(|t| t.uid == uid).ok_or_else(|| "找不到这份文本".to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextPreview {
    ticket: u64,
    preview: Preview,
    /// 可以连上的原著（别的、语言不同的文本）
    candidates: Vec<TextSummary>,
    /// 这个附件已经解析过的文本（uid）：确认后是重新解析（`concept_text_reparse`），不再存第二份
    existing: Option<String>,
    converter: Option<String>,
    mock: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Prepared {
    Epub(Box<TextPreview>),
    Pdf { ticket: u64, pages: u32, limit: u32, over_limit: bool, has_mathpix: bool, cost_usd: f64, budget_usd: f64, month_spent_usd: f64, mock: bool, existing: Option<String> },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnitInfo {
    index: usize,
    key: String,
    label: String,
    body: usize,
    sidenotes: usize,
    notes: usize,
    pages: Option<(String, String)>,
    aligned: Option<bool>,
    other_count: Option<usize>,
    /// 这一章是怎么对上的：exact 段数相同 / fitted 算法对的 / none 没对上（没有译本是空）
    method: Option<align::Method>,
    /// 算法对的章：对得稳的段落占多少（0–1）、是不是要提示「可能有偏差」
    confidence: Option<f32>,
    low: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextView {
    summary: TextSummary,
    units: Vec<UnitInfo>,
    translation: Option<TextSummary>,
    aligned_units: usize,
    mismatched_units: Vec<String>,
    /// 段数不同、算法对的章有几章；其中置信度低的
    fitted_units: usize,
    low_units: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParaView {
    seq: usize,
    key: String,
    role: Role,
    text: String,
    page: Option<String>,
    breaks: Vec<text::PageBreak>,
    attached: Option<usize>,
    /// 对齐的另一边（seq）：一段可能对着几段，没对上是空的
    partners: Vec<usize>,
}

fn para_view(p: &text::Paragraph, partners: Vec<usize>) -> ParaView {
    ParaView { seq: p.seq, key: p.key.clone(), role: p.role, text: p.text.clone(), page: p.page.clone(), breaks: p.breaks.clone(), attached: p.attached, partners }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnitView {
    unit: UnitInfo,
    paragraphs: Vec<ParaView>,
    /// 对齐的译本里这一章（含旁注、注释）和紧挨在前面的导读
    translation: Vec<ParaView>,
    aligned: bool,
    /// 合并（一对多、多对一）的有几组、落空的有几段（算法对的章）
    merged: usize,
    unmatched: usize,
}

// ---------- 书（原著 + 译本 + 对齐） ----------

struct Loaded {
    original: Text,
    translation: Option<(String, Text)>,
    alignment: Option<Alignment>,
}

fn load_books(c: &Connection, uid: &str, translation_uid: Option<&str>) -> Result<Loaded, String> {
    let original = store::text_load(c, uid)?;
    let related = match translation_uid {
        Some(t) => {
            if store::partner(c, t)?.as_ref().is_none_or(|(o, is_translation)| o != uid || *is_translation) {
                return Err("这份译本已经改了关联。".into());
            }
            Some(t.to_string())
        }
        None => store::partner(c, uid)?.and_then(|(t, is_translation)| is_translation.then_some(t)),
    };
    let (translation, alignment) = match related {
        Some(t) => {
            let text = store::text_load(c, &t)?;
            // 旧算法算的对齐在这里按新算法重算、存回去
            let al = store::alignment_ensure(c, uid, &original, &t, &text, &apptext::now_iso())?;
            (Some((t, text)), Some(al))
        }
        _ => (None, None),
    };
    Ok(Loaded { original, translation, alignment })
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct BookPosition {
    pub text: String,
    pub unit: usize,
    pub seq: usize,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct BookPassageAt {
    #[serde(flatten)]
    pub position: BookPosition,
    pub title: String,
    pub original: Option<BookPosition>,
}

/// 原文层的书和文本表共用 seq。译本附注沿所附正文找原著，落点保留附注自己的 seq。
pub fn passage_at(c: &Connection, uid: &str, seq: i64, material_title: &str) -> Result<Option<BookPassageAt>, String> {
    let row = c.query_row(
        "SELECT p.unit, COALESCE(NULLIF(t.title, ''), NULLIF(?3, ''), i.title, ''), o.uid, p.attached
         FROM concept_paragraphs p JOIN concept_texts t ON t.id = p.text_id
         LEFT JOIN concept_texts o ON o.id = t.original_id LEFT JOIN items i ON i.id = t.item_id
         WHERE t.uid = ?1 AND p.seq = ?2",
        params![uid, seq, material_title],
        |r| Ok((r.get::<_, i64>(0)? as usize, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, Option<i64>>(3)?)),
    ).optional().map_err(err)?;
    let Some((unit, title, original_uid, attached)) = row else { return Ok(None) };
    let seq = seq as usize;
    let mut original = None;
    if let Some(o) = original_uid {
        let alignment = match store::alignment_load(c, &o, uid)? {
            Some(a) => Some(a),
            None => load_books(c, &o, Some(uid))?.alignment,
        };
        if let Some(other_seq) = alignment.and_then(|a| {
            a.original_of(seq).into_iter().next()
                .or_else(|| attached.and_then(|body| a.original_of(body as usize).into_iter().next()))
        }) {
            let other_unit = c.query_row(
                "SELECT p.unit FROM concept_paragraphs p JOIN concept_texts t ON t.id = p.text_id WHERE t.uid = ?1 AND p.seq = ?2",
                params![o, other_seq as i64], |r| Ok(r.get::<_, i64>(0)? as usize),
            ).optional().map_err(err)?;
            original = other_unit.map(|unit| BookPosition { text: o, unit, seq: other_seq });
        }
    }
    Ok(Some(BookPassageAt { position: BookPosition { text: uid.into(), unit, seq }, title, original }))
}

fn unit_infos(t: &Text, alignment: Option<&Alignment>) -> Vec<UnitInfo> {
    let pv = text::preview(t);
    pv.units
        .into_iter()
        .map(|u| {
            let a = alignment.and_then(|a| a.units.iter().find(|x| x.unit == u.index));
            UnitInfo { index: u.index, key: u.key, label: u.label, body: u.counts.body, sidenotes: u.counts.sidenote, notes: u.counts.note, pages: u.pages, aligned: a.map(|x| x.aligned), other_count: a.map(|x| x.other_count), method: a.map(|x| x.method), confidence: a.map(|x| x.confidence), low: a.map(|x| x.low) }
        })
        .collect()
}

// ---------- 附件 ----------

pub struct AttachmentFile {
    pub path: PathBuf,
    /// epub / pdf
    pub ext: String,
    pub item_id: Option<i64>,
    pub sha256: String,
    pub name: String,
}

/// 附件文件在哪、是什么格式（解析成文本用）
pub fn attachment_file(c: &Connection, studio: &crate::studio::Studio, attachment_id: i64) -> Result<AttachmentFile, String> {
    let (item_id, sha, ext, name): (Option<i64>, Option<String>, Option<String>, Option<String>) = c
        .query_row("SELECT a.item_id, a.sha256, f.ext, COALESCE(a.title, a.original_name) FROM attachments a LEFT JOIN files f ON f.sha256 = a.sha256 WHERE a.id = ?1 AND a.deleted_at IS NULL", [attachment_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .optional()
        .map_err(err)?
        .ok_or("找不到这个附件（可能在回收站里）")?;
    let library::Openable::File(path) = library::attachment_target(c, studio, attachment_id)? else { return Err("这个附件是网址，不是文件，解析不了。".into()) };
    let ext = ext.unwrap_or_default().to_ascii_lowercase();
    if ext != "epub" && ext != "pdf" {
        return Err("只能解析 EPUB 和 PDF 附件。".into());
    }
    Ok(AttachmentFile { path, ext, item_id, sha256: sha.unwrap_or_default(), name: name.unwrap_or_default() })
}

// ---------- 命令：解析成文本 ----------

fn candidates(c: &Connection, language: &str, item_id: Option<i64>) -> Result<Vec<TextSummary>, String> {
    Ok(summaries(c)?.into_iter().filter(|t| t.language != language && t.original_uid.is_none() && (item_id.is_none() || t.item_id != item_id)).collect())
}

fn text_preview(c: &Connection, concept: &ConceptState, t: Ticket) -> Result<TextPreview, String> {
    let Ticket::Text { text, attachment_id, item_id, meta, .. } = &t else { return Err("内部错误：不是文本".into()) };
    let preview = text::preview(text);
    let existing = store::text_of_attachment(c, *attachment_id)?;
    let cands = candidates(c, &text.language, *item_id)?;
    let converter = meta.converter.clone();
    Ok(TextPreview { ticket: concept.ticket(t), preview, candidates: cands, existing, converter, mock: mock_mode() })
}

/// EPUB → 文本和存的时候附带的信息
pub fn parse_epub(bytes: &[u8]) -> Result<(Text, store::Meta), String> {
    let book = concept_engine::epub::read(bytes)?;
    let t = text::from_book(&book, None);
    if t.paragraphs.iter().all(|p| p.role != Role::Body) {
        return Err("这本 EPUB 里没认出正文段落。".into());
    }
    let meta = store::Meta { creators: t.creators.clone(), publisher: t.publisher.clone(), date: t.date.clone(), identifiers: t.identifiers.clone(), warnings: t.warnings.clone(), converter: None, pages: None };
    Ok((t, meta))
}

/// 存一份解析好的文本：先做「导入前」备份；译本连上原著并对齐。返回 uid
#[allow(clippy::too_many_arguments)]
pub fn save_text(c: &Connection, backups: &Path, text: &Text, meta: &store::Meta, attachment_id: Option<i64>, item_id: Option<i64>, sha256: &str, original_uid: Option<&str>) -> Result<String, String> {
    crate::import::backup_before(c, backups)?;
    save_text_in(c, text, meta, attachment_id, item_id, sha256, original_uid)
}

/// 同 `save_text`，不备份：调用的人在事务外面先备份过了（知识库种 EPUB 整个在一个事务里，`VACUUM INTO` 不能在事务里跑）
pub fn save_text_in(c: &Connection, text: &Text, meta: &store::Meta, attachment_id: Option<i64>, item_id: Option<i64>, sha256: &str, original_uid: Option<&str>) -> Result<String, String> {
    let tx = crate::common::Tx::begin(c)?;
    let uid = new_uid()?;
    let now = apptext::now_iso();
    store::text_save(&tx, &store::NewText { uid: &uid, item_id, attachment_id, source_sha256: sha256, text, meta: meta.clone(), original_uid, now: &now })?;
    if let Some(o) = original_uid {
        let original = store::text_load(&tx, o)?;
        store::alignment_save(&tx, o, &uid, &align::align(&original, text), &now)?;
    }
    crate::kb::layer::book(&tx, &uid, &now)?;
    tx.commit()?;
    Ok(uid)
}

/// 文献库里的一个 EPUB / PDF 附件：EPUB 直接解析出结构预览；PDF 先算页数和费用
#[tauri::command(async)]
pub fn concept_text_prepare(state: State<AppState>, agent: State<AgentState>, key_state: State<KeyState>, concept: State<ConceptState>, attachment_id: i64) -> Result<Prepared, String> {
    let file = state.with_db(|c| attachment_file(c, &crate::studio::resolve(c, &state.paths.root), attachment_id))?;
    let bytes = std::fs::read(&file.path).map_err(|e| format!("读不了附件文件：{e}"))?;
    if file.ext == "pdf" {
        let s = settings(&state);
        let pages = crate::pdf::page_count(&bytes)?;
        if pages == 0 {
            return Err("这份 PDF 一页都没有。".into());
        }
        let spent = Ledger::new(&state.paths.root).month_total(apptext::now_iso().get(..7).unwrap_or("")).unwrap_or(0.0);
        let existing = state.with_db(|c| store::text_of_attachment(c, attachment_id))?;
        let ticket = concept.ticket(Ticket::Pdf { attachment_id, pages });
        let has_mathpix = mock_mode() || crate::gateway::keys::present_in(&state, &agent, &key_state, ApiKey::Mathpix);
        return Ok(Prepared::Pdf { ticket, pages, limit: s.pdf_page_limit, over_limit: pages > s.pdf_page_limit, has_mathpix, cost_usd: pages as f64 * crate::pdf::mathpix::PAGE_USD, budget_usd: format_agent::budget(&state), month_spent_usd: spent, mock: mock_mode(), existing });
    }
    let (mut t, meta) = parse_epub(&bytes)?;
    // 重新解析：默认沿用原来的段落号写法（预览里还可以换）
    if let Some(n) = state.with_db(|c| reparse::numbering_of(c, attachment_id))?
        && t.numbering != Some(n)
    {
        t.renumber(n);
    }
    let ticket = Ticket::Text { text: Box::new(t), attachment_id, item_id: file.item_id, sha256: file.sha256, meta };
    state.with_db(|c| Ok(Prepared::Epub(Box::new(text_preview(c, &concept, ticket)?))))
}

/// PDF：用户确认后转文字。有 Mathpix 密钥（或模拟模式）走 Mathpix；`local` 或没有密钥时用本机取文字（扫描页本机识别）
#[tauri::command(async)]
pub fn concept_pdf_convert(state: State<AppState>, agent: State<AgentState>, key_state: State<KeyState>, concept: State<ConceptState>, ticket: u64, local: bool) -> Result<TextPreview, String> {
    let Ticket::Pdf { attachment_id, pages } = concept.take(ticket)? else { return Err("这次确认已经过期，请重新确认。".into()) };
    let file = state.with_db(|c| attachment_file(c, &crate::studio::resolve(c, &state.paths.root), attachment_id))?;
    let bytes = std::fs::read(&file.path).map_err(|e| format!("读不了附件文件：{e}"))?;
    let title = file.name.trim_end_matches(".pdf").to_string();
    let use_mathpix = !local && (mock_mode() || crate::gateway::keys::present_in(&state, &agent, &key_state, ApiKey::Mathpix));
    let _converting = Converting::claim(&concept)?;
    let stop = AtomicBool::new(false);
    let (t, converter, mut warnings) = if use_mathpix {
        // 交给 engine-pdf：月上限照 Pith 的，账记在引擎的共用账本；模拟模式用引擎的假服务
        let mock = mock_mode();
        let s = settings(&state);
        let opts = crate::pdf::mathpix::options(&state.paths.root, s.mathpix_base.as_deref(), mock);
        let keys = if mock { engine_pdf::mathpix::Keys::new("mock", "mock") } else { crate::pdf::mathpix::keys(&crate::gateway::keys::load_from(&agent, &key_state, ApiKey::Mathpix)?)? };
        let meter = (!mock).then(|| Meter::new(&state.paths.root, format_agent::budget(&state)));
        let done = crate::pdf::mathpix::convert(&bytes, &keys, &opts, meter.as_ref(), &stop, &|_| {})?;
        let mut w = if mock {
            vec!["模拟模式：没有真的调用 Mathpix，用 PDF 的文字层拼成识别结果。".to_string()]
        } else {
            vec![format!("Mathpix 转了 {} 页，费用 ${:.3}{} 已记进用量。", done.pages, done.usd, if done.estimated { "（按估计记的）" } else { "" })]
        };
        if done.deleted == Some(false) {
            w.push("Mathpix 上的副本没删掉，可以到 console.mathpix.com 手动删除。".to_string());
        }
        (text_mathpix::from_lines(&done.lines, Some(&done.mmd), &title, None)?, if mock { "mathpix（模拟）" } else { "mathpix" }.to_string(), w)
    } else {
        // 本机：每页的文字层，扫描页在本机识别（不花钱）
        let p = crate::pdf::pages(&bytes, usize::MAX, &stop)?;
        let texts: Vec<String> = p.pages.iter().map(|x| crate::pdf::tidy(&x.text)).collect();
        let ocr = p.pages.iter().filter(|x| x.source == crate::pdf::Source::Ocr).count();
        let mut w = vec!["用的是本机取文字（没有 Mathpix 密钥或选了本机）：段落可能断得不对，公式、表格不会整理。".to_string()];
        if ocr > 0 {
            w.push(format!("{ocr} 页是扫描页，在本机识别的，可能有错字。"));
        }
        (text_mathpix::from_pages(&texts, &title, None), "local".to_string(), w)
    };
    if t.paragraphs.iter().all(|p| p.role != Role::Body) {
        return Err("这份 PDF 里没取出正文。".into());
    }
    warnings.extend(t.warnings.clone());
    let meta = store::Meta { warnings, converter: Some(converter), pages: Some(pages), ..Default::default() };
    let ticket = Ticket::Text { text: Box::new(t), attachment_id, item_id: file.item_id, sha256: file.sha256, meta };
    state.with_db(|c| text_preview(c, &concept, ticket))
}

/// 换段落号的写法（存之前）
#[tauri::command(async)]
pub fn concept_text_renumber(state: State<AppState>, concept: State<ConceptState>, ticket: u64, numbering: Numbering) -> Result<TextPreview, String> {
    let mut t = concept.take(ticket)?;
    if let Ticket::Text { text, .. } = &mut t {
        text.renumber(numbering);
    } else {
        return Err("这次确认已经过期，请重新确认。".into());
    }
    state.with_db(|c| text_preview(c, &concept, t))
}

/// 确认后存：先做「导入前」备份；译本连上原著并对齐
#[tauri::command(async)]
pub fn concept_text_save(state: State<AppState>, concept: State<ConceptState>, ticket: u64, original_uid: Option<String>) -> Result<TextSummary, String> {
    let t = concept.take(ticket)?;
    let Ticket::Text { text, attachment_id, item_id, sha256, meta, .. } = &t else { return Err("这次确认已经过期，请重新确认。".into()) };
    let saved = state.with_db(|c| {
        reparse::refuse_second(c, *attachment_id)?;
        let uid = save_text(c, &state.paths.backups, text, meta, Some(*attachment_id), *item_id, sha256, original_uid.as_deref())?;
        summary(c, &uid)
    });
    if saved.is_err() {
        concept.put_back(ticket, t);
    }
    saved
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReparseResult {
    summary: TextSummary,
    report: reparse::Reparsed,
}

/// 附件已经解析过：确认后重新解析。就地换掉这份文本（uid、译本关联都在），重新对齐（`concept::reparse`）。
/// 先做「导入前」备份；中途出错整个回滚
#[tauri::command(async)]
pub fn concept_text_reparse(state: State<AppState>, concept: State<ConceptState>, ticket: u64) -> Result<ReparseResult, String> {
    let t = concept.take(ticket)?;
    let Ticket::Text { text, attachment_id, sha256, meta, .. } = &t else { return Err("这次确认已经过期，请重新确认。".into()) };
    let done = state.with_db(|c| {
        let uid = store::text_of_attachment(c, *attachment_id)?.ok_or("这个附件还没有解析过。")?;
        let report = reparse::apply(c, &state.paths.backups, &uid, text, meta, sha256)?;
        Ok(ReparseResult { summary: summary(c, &uid)?, report })
    });
    if done.is_err() {
        concept.put_back(ticket, t);
    }
    done
}

/// 改一份译本对应的原著（或取消关联），重新对齐
#[tauri::command(async)]
pub fn concept_text_link(state: State<AppState>, uid: String, original_uid: Option<String>) -> Result<TextSummary, String> {
    let now = apptext::now_iso();
    state.with_db(|c| {
        store::text_link(c, &uid, original_uid.as_deref(), &now)?;
        if let Some(o) = &original_uid {
            let (original, translation) = (store::text_load(c, o)?, store::text_load(c, &uid)?);
            store::alignment_save(c, o, &uid, &align::align(&original, &translation), &now)?;
        }
        summary(c, &uid)
    })
}

#[tauri::command(async)]
pub fn concept_text_delete(state: State<AppState>, uid: String) -> Result<(), String> {
    state.with_db(|c| store::text_delete(c, &uid))
}

#[tauri::command(async)]
pub fn concept_texts_list(state: State<AppState>) -> Result<Vec<TextSummary>, String> {
    state.with_db(|c| summaries(c))
}

/// 文献库的附件上「解析成文本」按钮：这个附件解析过没有
#[tauri::command(async)]
pub fn concept_attachment_text(state: State<AppState>, attachment_id: i64) -> Result<Option<String>, String> {
    state.with_db(|c| store::text_of_attachment(c, attachment_id))
}

#[tauri::command(async)]
pub fn concept_text_get(state: State<AppState>, uid: String) -> Result<TextView, String> {
    state.with_db(|c| {
        let loaded = load_books(c, &uid, None)?;
        let s = summary(c, &uid)?;
        let translation = loaded.translation.as_ref().and_then(|(t, _)| summary(c, t).ok());
        let al = loaded.alignment.as_ref();
        Ok(TextView {
            units: unit_infos(&loaded.original, al),
            aligned_units: al.map(|a| a.units.iter().filter(|u| u.aligned).count()).unwrap_or(0),
            mismatched_units: al.map(|a| a.mismatched().iter().map(|u| u.key.clone()).collect()).unwrap_or_default(),
            fitted_units: al.map(|a| a.units.iter().filter(|u| u.method == align::Method::Fitted).count()).unwrap_or(0),
            low_units: al.map(|a| a.low().iter().map(|u| u.key.clone()).collect()).unwrap_or_default(),
            summary: s,
            translation,
        })
    })
}

/// 一章的段落（原著）和对齐的译本那一章（含旁注、注释）、紧挨在前面的导读
#[tauri::command(async)]
pub fn concept_unit_get(state: State<AppState>, uid: String, unit: usize, translation: Option<String>) -> Result<UnitView, String> {
    state.with_db(|c| unit_view(c, &uid, unit, translation.as_deref()))
}

fn unit_view(c: &Connection, uid: &str, unit: usize, translation: Option<&str>) -> Result<UnitView, String> {
    let l = load_books(c, uid, translation)?;
    let t = &l.original;
    let info = unit_infos(t, l.alignment.as_ref()).into_iter().find(|u| u.index == unit).ok_or("找不到这一章")?;
    let paragraphs: Vec<ParaView> = t.paragraphs.iter().filter(|p| p.unit == unit).map(|p| para_view(p, l.alignment.as_ref().map(|a| a.other_of(p.seq)).unwrap_or_default())).collect();
    let mut translation = Vec::new();
    let mut aligned = false;
    let (mut merged, mut unmatched) = (0, 0);
    if let (Some((_, zh)), Some(al)) = (&l.translation, &l.alignment)
        && let Some(ua) = al.units.iter().find(|u| u.unit == unit)
        && let Some(zu) = ua.other_unit
    {
        aligned = ua.aligned;
        (merged, unmatched) = (ua.merged, ua.unmatched);
        // 紧挨在前面的导读
        let mut g = zu;
        let mut guides = Vec::new();
        while g > 0 && zh.units[g - 1].kind == UnitKind::Guide {
            g -= 1;
            guides.push(g);
        }
        guides.reverse();
        for gu in guides {
            translation.extend(zh.paragraphs.iter().filter(|p| p.unit == gu).map(|p| para_view(p, Vec::new())));
        }
        let body: HashSet<_> = zh.paragraphs.iter().filter(|p| p.unit == zu && p.role == Role::Body).map(|p| p.seq).collect();
        translation.extend(zh.paragraphs.iter().filter(|p| {
            p.unit == zu || (matches!(p.role, Role::Sidenote | Role::Note) && p.attached.is_some_and(|seq| body.contains(&seq)))
        }).map(|p| para_view(p, al.original_of(p.seq))));
    }
    Ok(UnitView { unit: info, paragraphs, translation, aligned, merged, unmatched })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_books_uses_the_requested_translation_and_checks_its_link() {
        let (_dir, state, en, zh, _) = crate::concept::tests::library_with_books("concept-picked-translation");
        state.with_db(|c| {
            let mut text = store::text_load(c, &zh)?;
            text.title = "另一份中译".into();
            let newer = save_text_in(c, &text, &store::Meta::default(), None, None, "second", Some(&en))?;
            assert_eq!(load_books(c, &en, None)?.translation.unwrap().0, newer);
            let selected = load_books(c, &en, Some(&zh))?;
            assert_eq!(selected.translation.unwrap().0, zh);
            assert_eq!(selected.alignment, store::alignment_load(c, &en, &zh)?);
            store::text_link(c, &zh, None, &apptext::now_iso())?;
            assert_eq!(load_books(c, &en, Some(&zh)).err().as_deref(), Some("这份译本已经改了关联。"));
            Ok(())
        }).unwrap();
    }

    #[test]
    fn unit_view_includes_translation_notes_attached_from_another_unit() {
        let (_dir, state, en, zh, _) = crate::concept::tests::library_with_books("concept-translation-notes");
        state.with_db(|c| {
            let text = store::text_load(c, &zh)?;
            let note = text.paragraph("I.i.3 旁注").unwrap();
            let body = note.attached.unwrap();
            let other_unit = text.paragraph("I.iii.1").unwrap().unit;
            c.execute("UPDATE concept_paragraphs SET unit = ?1 WHERE text_id = ?2 AND seq = ?3",
                params![other_unit as i64, store::text_id(c, &zh)?, note.seq as i64]).map_err(err)?;
            let at = passage_at(c, &zh, note.seq as i64, &text.title)?.unwrap();
            let original = at.original.unwrap();
            assert_eq!(original.text, en);
            let view = unit_view(c, &en, original.unit, Some(&zh))?;
            assert!(view.aligned);
            assert!(view.translation.iter().any(|p| p.seq == body && p.role == Role::Body));
            assert_eq!(view.translation.iter().filter(|p| p.seq == at.position.seq && p.attached == Some(body)).count(), 1);
            Ok(())
        }).unwrap();
    }
}
