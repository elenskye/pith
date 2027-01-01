//! 最新一版 Word 落没落后于现在的稿子：拿排版记录里大纲、参考文献、各章、图的散列和现在盘上的比，数据比填出来的数。
//! 核对、读回、写章都用这一处。只读；认不出的照实说，不猜。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use engine_word::{Cancel, package::Package};
use serde::Serialize;
use zotero_import::util::sha256_hex;

use crate::Studio;

use super::data::DataScope;
use super::layout::{self, OUTLINE, REFERENCES};
use super::metrics::{self, Data};
use super::{Names, Rejected, newest, record, report_folder};

/// 一句话里最多列几个文件
const LISTED: usize = 8;

#[derive(Clone, Debug, Default, Serialize)]
pub(crate) struct WordState {
    /// `none` 还没排过；`current` 和现在的稿子一致；`behind` 落后；`unknown` 认不出
    pub(crate) state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) version: Option<u64>,
    /// Studio 相对路径
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) file: Option<String>,
    /// 排这一版以后改了、加了、删了的文件（相对报告文件夹；大纲、参考文献、图也算）
    pub(crate) changed: Vec<String>,
    pub(crate) added: Vec<String>,
    pub(crate) removed: Vec<String>,
    /// 数据文件换过内容
    pub(crate) data_changed: bool,
    /// 填进 Word 的数里有几个和现在的不一样
    pub(crate) values_changed: usize,
    /// 为什么认不出
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) why: Option<String>,
}

impl WordState {
    fn unknown(mut self, why: impl Into<String>) -> Self {
        self.state = "unknown";
        self.why = Some(why.into());
        self
    }

    /// 「改了 01.md、加了 02.md；数据变了」
    fn differences(&self) -> String {
        let list = |verb: &str, files: &[String]| (!files.is_empty()).then(|| {
            let more = if files.len() > LISTED { format!(" 等 {} 个", files.len()) } else { String::new() };
            format!("{verb} {}{more}", files[..files.len().min(LISTED)].join("、"))
        });
        let data = (self.values_changed > 0).then(|| format!("数据变了，{} 个填进去的数不一样", self.values_changed));
        [list("改了", &self.changed), list("加了", &self.added), list("删了", &self.removed), data].into_iter().flatten().collect::<Vec<_>>().join("；")
    }

    fn same_values(&self) -> &'static str {
        if self.data_changed && self.values_changed == 0 { "数据文件变过，填进去的数没变。" } else { "" }
    }

    /// 核对结果里的一句
    pub(crate) fn line(&self) -> String {
        let version = self.version.unwrap_or_default();
        match self.state {
            "none" => "还没排过 Word。".into(),
            "current" => format!("最新的 Word v{version} 和现在的稿子一致。{}", self.same_values()),
            "behind" => format!("最新的 Word v{version} 落后于现在的稿子：{}。{}", self.differences(), self.same_values()),
            _ => format!("认不出最新的 Word 落没落后：{}。", self.why.as_deref().unwrap_or_default()),
        }
    }

    /// 写完一份稿件以后的一句；不用说的是空的
    pub(crate) fn after_write(&self) -> Option<String> {
        matches!(self.state, "behind" | "unknown").then(|| self.line())
    }

    /// 读回结果的第一行。`read`：读的是哪一版
    pub(super) fn read_back(&self, read: u64) -> String {
        if self.version.is_some_and(|latest| latest != read) {
            return format!("读回的是 v{read}，不是最新的。{}", self.line());
        }
        match self.state {
            "behind" => format!("读回的是旧稿排出的 v{read}，现在的 Markdown 还没排：{}。{}", self.differences(), self.same_values()),
            "current" => format!("读回的 v{read} 就是现在的 Markdown 排的。{}", self.same_values()),
            _ => format!("认不出读回的 v{read} 是不是现在的 Markdown 排的：{}。", self.why.as_deref().unwrap_or_default()),
        }
    }
}

/// 报告 `folder` 的。文件夹认不出就是 `unknown`，不报错
pub(crate) fn of(studio: &Studio, scope: &DataScope, folder: &str) -> WordState {
    match report_folder(studio, folder, false) {
        Ok((name, dir)) => compare(studio, scope, name, &dir),
        Err(_) => WordState::default().unknown("读不了报告文件夹"),
    }
}

/// 不拿锁、不写文件；读回时在报告锁里调，所以登记的文件夹要先取好（`scope`）
pub(super) fn compare(studio: &Studio, scope: &DataScope, name: &str, dir: &Path) -> WordState {
    let mut out = WordState { state: "none", ..Default::default() };
    let known = record::peek(dir);
    let blank = record::Record::default();
    let found = newest(dir, Names { name, record: known.as_ref().ok().and_then(Option::as_ref).unwrap_or(&blank) });
    let (version, path) = match found {
        Ok(Some(found)) => found,
        Ok(None) => return out,
        Err(Rejected::Refused(why)) => return out.unknown(why.trim_end_matches('。')),
        Err(_) => return out.unknown("读不了报告版本"),
    };
    let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    (out.version, out.file) = (Some(version), Some(format!("Reports/{name}/{file}")));
    let record = match known {
        Ok(record) => record.unwrap_or_default(),
        Err(why) => return out.unknown(why),
    };
    let origin = match record::origin(dir, name, version, &file, &record, &Cancel::default()) {
        Ok(Some(origin)) => origin,
        Ok(None) => return out.unknown(format!("v{version} 没有排版记录")),
        Err(_) => return out.unknown(format!("找不准 v{version} 的原稿")),
    };
    if origin.lower.is_some() || origin.entry.pristine_from.is_some() {
        return out.unknown(format!("v{version} 是另存的，没记是照哪一稿"));
    }
    let entry = origin.entry;
    if entry.chapters.is_empty() {
        return out.unknown(format!("v{version} 没记下排版时的稿子"));
    }
    let Ok(root) = dir.canonicalize() else { return out.unknown("读不了报告文件夹") };

    let mut problems = Vec::new();
    let outline_md = layout::read_optional(&root, OUTLINE, "layout", &mut problems);
    let outline = layout::outline(&root, outline_md.as_deref(), &mut problems);
    let (mut now, mut pictures) = (BTreeMap::new(), BTreeSet::new());
    let fixed = [OUTLINE, REFERENCES].map(|file| (file, root.join(file)));
    for (file, path) in fixed.iter().map(|(file, path)| (*file, path.as_path())).chain(outline.chapters()) {
        match fs::read(path) {
            Ok(bytes) => {
                now.insert(file.to_string(), sha256_hex(&bytes));
                if !matches!(file, OUTLINE | REFERENCES) {
                    pictures.extend(layout::pictures(&String::from_utf8_lossy(&bytes)));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return out.unknown(format!("读不了 {file}")),
        }
    }
    out.differ(&entry.chapters, &now);

    let pictures: BTreeMap<String, String> = pictures.into_iter()
        .filter_map(|src| Some((layout::local_path(&root, &src).ok().and_then(|path| fs::read(path).ok())?, src)))
        .map(|(bytes, src)| (src, sha256_hex(&bytes))).collect();
    let mut blind = None;
    match &entry.pictures {
        Some(then) => out.differ(then, &pictures),
        // 早先的没记图：原样在留底里的就是没换过
        None if !pictures.is_empty() => {
            let kept: BTreeSet<String> = origin.pristine.as_deref().and_then(|bytes| Package::read(bytes).ok()).map(|package| {
                package.names().into_iter().filter(|name| name.starts_with("word/media/")).filter_map(|name| package.get(name)).map(sha256_hex).collect()
            }).unwrap_or_default();
            if pictures.values().any(|sha| !kept.contains(sha)) {
                blind = Some(format!("v{version} 没记用了哪些图，图换没换过看不出"));
            }
        }
        None => {}
    }

    if let Some(then) = &entry.data {
        match outline.load_data(studio, scope, &mut problems) {
            Data::Ready(now) => {
                out.data_changed = now.sha256 != then.sha256;
                out.values_changed = then.filled.iter().filter(|(slot, was)| metrics::shown_now(&now.metrics, slot).as_ref() != Some(*was)).count();
            }
            Data::Bad => blind = Some("数据现在读不了，填进去的数没比".into()),
            // 「数据」那行没了，大纲已经算改过
            Data::None => {}
        }
    }
    let behind = !(out.changed.is_empty() && out.added.is_empty() && out.removed.is_empty()) || out.values_changed > 0;
    match blind {
        Some(why) if !behind => out.unknown(why),
        _ => WordState { state: if behind { "behind" } else { "current" }, ..out },
    }
}

impl WordState {
    fn differ(&mut self, then: &BTreeMap<String, String>, now: &BTreeMap<String, String>) {
        for (file, sha) in now {
            match then.get(file) {
                None => self.added.push(file.clone()),
                Some(was) if was != sha => self.changed.push(file.clone()),
                Some(_) => {}
            }
        }
        self.removed.extend(then.keys().filter(|file| !now.contains_key(*file)).cloned());
    }
}
