//! 提交稿的基准：`.pith/base.json` 和 `.pith/base/`，建提交稿时写一次，以后不改，读的时候核散列。
//! 有这份 `base.json` 的报告文件夹就是提交稿（`studio_index` 也照它认，不收进索引）。

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use zotero_import::util::sha256_hex;

use super::against::Side;
use super::layout::{OUTLINE, REFERENCES};

pub(super) const FILE: &str = ".pith/base.json";
/// 大纲、各章、参考文献和数据的原文；图只记散列
pub(super) const TEXTS: &str = ".pith/base";
pub(super) const DATA: &str = ".pith/base/metrics.json";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Base {
    schema: u32,
    /// 来自哪份（`Reports/<名>`）、什么时候建的（和 Studio 日志那条同一个时刻）
    pub(super) from: String,
    pub(super) at: String,
    /// 复制了哪些文件 → SHA-256
    pub(super) files: BTreeMap<String, String>,
    /// 各章，照大纲的先后
    pub(super) chapters: Vec<String>,
    pub(super) data: Option<BaseData>,
    pub(super) terms: Vec<String>,
    /// 上面几样合起来的 SHA-256
    seal: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct BaseData {
    /// 大纲里写的路径
    pub(super) path: String,
    pub(super) sha256: String,
}

impl Base {
    /// `at`、`files` 由调用方填，`seal` 由 [`Base::sealed`] 定
    pub(super) fn new(from: String, chapters: Vec<String>, data: Option<BaseData>, terms: Vec<String>) -> Self {
        Self { schema: 1, from, chapters, data, terms, ..Default::default() }
    }

    /// 封好、写成 JSON
    pub(super) fn sealed(&mut self) -> Result<Vec<u8>, String> {
        self.seal = self.sum()?;
        serde_json::to_vec_pretty(self).map_err(crate::common::err)
    }

    fn sum(&self) -> Result<String, String> {
        let open = Self { seal: String::new(), ..self.clone() };
        serde_json::to_vec(&open).map(|bytes| sha256_hex(&bytes)).map_err(crate::common::err)
    }

    /// 存了原文的那几份
    pub(super) fn is_text(&self, file: &str) -> bool {
        matches!(file, OUTLINE | REFERENCES) || self.chapters.iter().any(|chapter| chapter == file)
    }
}

/// 核过散列的基准
pub(super) struct Opened {
    pub(super) base: Base,
    texts: BTreeMap<String, String>,
    /// 建的时候那份 `metrics.json`
    pub(super) data: Option<Vec<u8>>,
}

impl Opened {
    pub(super) fn side(&self) -> Side<'_> {
        let text = |file: &str| self.texts.get(file).map(String::as_str);
        Side {
            outline: text(OUTLINE),
            references: text(REFERENCES),
            chapters: self.base.chapters.iter().filter_map(|file| Some((file.as_str(), text(file)?))).collect(),
        }
    }
}

/// 实际文件的 SHA-256；不在、是链接、读不了是 `None`
pub(super) fn sha(path: &Path) -> Option<String> {
    path.symlink_metadata().ok().filter(|meta| meta.is_file())?;
    fs::read(path).ok().map(|bytes| sha256_hex(&bytes))
}

/// 是不是提交稿。只看 `base.json` 在不在，坏了也算
pub(super) fn exists(dir: &Path) -> bool {
    dir.join(".pith").symlink_metadata().is_ok_and(|meta| meta.is_dir())
        && dir.join(FILE).symlink_metadata().is_ok_and(|meta| meta.is_file())
}

/// 大纲没写题目时用文件夹名：提交稿用终稿的，Word 里不多出后缀
pub(super) fn title(dir: &Path, name: &str) -> String {
    match open(dir) {
        Some(Ok(opened)) => opened.base.from.trim_start_matches("Reports/").into(),
        _ => name.into(),
    }
}

/// 不是提交稿是 `None`；基准读不了、被改过是 `Err`，不能拿来比。只读
pub(super) fn open(dir: &Path) -> Option<Result<Opened, String>> {
    exists(dir).then(|| read(dir))
}

fn read(dir: &Path) -> Result<Opened, String> {
    let bad = |what: &str| format!("基准坏了（{what}），没法对照");
    let bytes = fs::read(dir.join(FILE)).map_err(|_| bad("base.json 读不了"))?;
    let base: Base = serde_json::from_slice(&bytes).map_err(|_| bad("base.json 不完整"))?;
    if base.schema != 1 {
        return Err("基准是更新的 Pith 写的，没法对照".into());
    }
    if base.sum()? != base.seal {
        return Err(bad("base.json 被改过"));
    }
    let mut texts = BTreeMap::new();
    for (file, sha256) in base.files.iter().filter(|(file, _)| base.is_text(file)) {
        let text = original(&dir.join(TEXTS).join(file), sha256).and_then(|bytes| String::from_utf8(bytes).ok())
            .ok_or_else(|| bad(&format!("{file} 的原文被改过或不在了")))?;
        texts.insert(file.clone(), text);
    }
    let data = base.data.as_ref().map(|data| original(&dir.join(DATA), &data.sha256).ok_or_else(|| bad("数据的原文被改过或不在了"))).transpose()?;
    Ok(Opened { base, texts, data })
}

/// 实际文件，散列对得上才交回
pub(super) fn original(path: &Path, sha256: &str) -> Option<Vec<u8>> {
    path.symlink_metadata().ok().filter(|meta| meta.is_file())?;
    fs::read(path).ok().filter(|bytes| sha256_hex(bytes) == sha256)
}
