//! Mathpix 交给 engine-pdf（1.2.0，`decisions/0042`）：报价在本机（第几页、多少钱），上传、等、下载 `lines.json`、
//! 删掉 Mathpix 上的副本、记账都在引擎。由行拼段落照旧在 `concept_engine::mathpix::from_lines`。
//!
//! - 花钱：月上限照 Pith 的（`Meter::check`，过了就不发）；要不要先问照引擎的（一次超过 $0.5、或所有 App 最近 24 小时
//!   合计超过 $5，agent-engine `CLAUDE.md`「五」）——概念研究的确认框每次都问，比引擎的严。
//! - 账：引擎记进共用账本（App 名见 `pdf::app_name`），Pith 不另记；用量圈、月上限从那里读（`agent::usage::Ledger`）。
//! - 模拟模式用引擎的 `FakeTransport::echo()`：用上传件的文字层拼成识别结果，不联网、不花钱、不记账。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use engine_pdf::mathpix::{self as mx, FakeTransport, Keys, Options};
use engine_pdf::{Cancel, Document};
use serde_json::Value;

use crate::gateway::port_meter::Meter;

pub const PAGE_USD: f64 = mx::PRICE_PER_PAGE;

#[derive(Debug)]
pub struct Done {
    /// `{"pages": [...]}`，`page` 是原文件的物理页码
    pub lines: Value,
    pub mmd: String,
    pub pages: u32,
    pub usd: f64,
    pub estimated: bool,
    /// Mathpix 上的副本删掉了没有（`None` 没上传）
    pub deleted: Option<bool>,
    /// Mathpix 上的编号（只有真跑的验收打出来看）
    #[cfg(test)]
    pub pdf_id: Option<String>,
}

/// 选项：`base` 是设置里改过的接口地址；模拟模式换成假的传输、不记账
pub fn options(data_dir: &std::path::Path, base: Option<&str>, mock: bool) -> Options {
    let mut o = Options { lines: true, app: super::app_name().into(), ledger: crate::net::ledger(data_dir), ..Default::default() };
    if let Some(b) = base.map(str::trim).filter(|b| !b.is_empty()) {
        o.base = b.trim_end_matches('/').to_string();
    }
    if mock {
        o.transport = Arc::new(FakeTransport::echo());
        o.ledger = mx::spend::Ledger::Off;
    }
    o
}

/// `pair` 是存在钥匙串里的 `app_id:app_key`
pub fn keys(pair: &str) -> Result<Keys, String> {
    let (id, key) = pair.split_once(':').ok_or("Mathpix 的密钥要有 app_id 和 app_key 两项。")?;
    Ok(Keys::new(id.trim(), key.trim()))
}

/// 整份转文字。先查月上限；`stop` 置上就停（引擎照样删副本、记已经花的）
pub fn convert(bytes: &[u8], keys: &Keys, opts: &Options, meter: Option<&Meter>, stop: &AtomicBool, progress: &dyn Fn(&str)) -> Result<Done, String> {
    let doc = Document::from_bytes(bytes).map_err(|e| e.to_string())?;
    let all: Vec<u32> = (1..=doc.page_count()).collect();
    let quote = mx::quote_with_options(&doc, &all, opts).map_err(|e| e.to_string())?;
    if let Some(m) = meter {
        m.check(quote.usd(), "Mathpix 转这份 PDF").map_err(|e| e.message)?;
    }
    let cancel = Cancel::new();
    if stop.load(Ordering::SeqCst) {
        return Err("停了。".into());
    }
    let watch = cancel.clone();
    let on = |p: mx::Progress| {
        if stop.load(Ordering::SeqCst) {
            watch.cancel();
        }
        if let (Some(done), Some(n)) = (p.num_pages_completed, p.num_pages) {
            progress(&format!("Mathpix 识别了 {done}/{n} 页"));
        }
    };
    match mx::run(&doc, &quote, keys, opts, &cancel, &on) {
        Ok(r) => {
            let lines = r.lines_json().ok_or("Mathpix 没交回 lines.json。")?;
            Ok(Done { lines, mmd: r.mmd, pages: r.usage.pages_billed, usd: r.usage.usd, estimated: r.usage.estimated, deleted: r.usage.remote_deleted, #[cfg(test)] pdf_id: r.usage.pdf_id })
        }
        Err(f) => {
            let spent = if f.usage.usd > 0.0 { format!("（已经花了 ${:.3}，记进了用量）", f.usage.usd) } else { String::new() };
            Err(format!("{}{spent}", f.error))
        }
    }
}
