//! 最新一版 Word 落没落后于现在的稿子：拿排版记录里大纲、参考文献、各章、图的散列和现在盘上的比，数据比填出来的数。
//! 核对、读回、写章都用这一处。只读；认不出的照实说，不猜。

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use engine_word::{Cancel, package::Package};
use serde::Serialize;
use zotero_import::util::sha256_hex;

use crate::Studio;

use super::data::DataScope;
use super::layout::{self, OUTLINE, Outline, REFERENCES};
use super::metrics::{self, Data};
use super::record::{self, Origin};
use super::{Names, Rejected, newest, report_folder};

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

/// 最新一版成品和它的排版记录
pub(super) struct Newest {
    pub(super) version: u64,
    pub(super) file: String,
    /// 早先排的旧稿没有记录，是 `None`
    pub(super) origin: Result<Option<Origin>, Untraced>,
}

/// 认不出是照哪一稿排的
pub(super) enum Untraced {
    /// 排版记录读不了：为什么
    Record(&'static str),
    /// 找不准原稿
    Source,
}

impl Newest {
    /// 还没排过是 `None`；定不下最新的是哪份是 `Err`
    pub(super) fn find(dir: &Path, name: &str) -> Result<Option<Self>, Rejected> {
        let known = record::peek(dir);
        let blank = record::Record::default();
        let Some((version, path)) = newest(dir, Names { name, record: known.as_ref().ok().and_then(Option::as_ref).unwrap_or(&blank) })? else { return Ok(None) };
        let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let origin = known.map_err(Untraced::Record)
            .and_then(|record| record::entry(dir, name, version, &file, &record.unwrap_or_default(), &Cancel::default()).map_err(|_| Untraced::Source));
        Ok(Some(Self { version, file, origin }))
    }
}

/// 调用方已经读进来的稿子，不再读第二遍；没有的自己读
#[derive(Default)]
pub(super) struct Seen<'a> {
    pub(super) outline: Option<&'a Outline>,
    pub(super) data: Option<&'a Data>,
    /// 大纲、参考文献、各章的原文
    pub(super) texts: BTreeMap<&'a str, &'a str>,
}

/// 不拿锁、不写文件；读回时在报告锁里调，所以登记的文件夹要先取好（`scope`）
pub(super) fn compare(studio: &Studio, scope: &DataScope, name: &str, dir: &Path) -> WordState {
    judge(studio, scope, name, dir, &Newest::find(dir, name), &Seen::default())
}

pub(super) fn judge(studio: &Studio, scope: &DataScope, name: &str, dir: &Path, newest: &Result<Option<Newest>, Rejected>, seen: &Seen<'_>) -> WordState {
    let mut out = WordState { state: "none", ..Default::default() };
    let Newest { version, file, origin } = match newest {
        Ok(Some(found)) => found,
        Ok(None) => return out,
        Err(Rejected::Refused(why)) => return out.unknown(why.trim_end_matches('。')),
        Err(_) => return out.unknown("读不了报告版本"),
    };
    (out.version, out.file) = (Some(*version), Some(format!("Reports/{name}/{file}")));
    let origin = match origin {
        Ok(Some(origin)) => origin,
        Ok(None) => return out.unknown(format!("v{version} 没有排版记录")),
        Err(Untraced::Record(why)) => return out.unknown(*why),
        Err(Untraced::Source) => return out.unknown(format!("找不准 v{version} 的原稿")),
    };
    if origin.lower.is_some() || origin.entry.pristine_from.is_some() {
        return out.unknown(format!("v{version} 是另存的，没记是照哪一稿"));
    }
    let entry = &origin.entry;
    if entry.chapters.is_empty() {
        return out.unknown(format!("v{version} 没记下排版时的稿子"));
    }
    let Ok(root) = dir.canonicalize() else { return out.unknown("读不了报告文件夹") };

    let mut problems = Vec::new();
    let own;
    let outline = match seen.outline {
        Some(outline) => outline,
        None => {
            let md = layout::read_optional(&root, OUTLINE, "layout", &mut problems);
            own = layout::outline(&root, md.as_deref(), &mut problems);
            &own
        }
    };
    // 插的图，和插它的那一章是不是排版时就这样
    let (mut now, mut pictures) = (BTreeMap::new(), BTreeMap::<String, bool>::new());
    let fixed = [OUTLINE, REFERENCES].map(|file| (file, root.join(file)));
    for (file, path) in fixed.iter().map(|(file, path)| (*file, path.as_path())).chain(outline.chapters()) {
        match seen.texts.get(file).map_or_else(|| fs::read(path).map(Cow::Owned), |md| Ok(Cow::Borrowed(md.as_bytes()))) {
            Ok(bytes) => {
                let sha = sha256_hex(&bytes);
                if !matches!(file, OUTLINE | REFERENCES) {
                    let same = entry.chapters.get(file) == Some(&sha);
                    for src in layout::pictures(&String::from_utf8_lossy(&bytes)) {
                        *pictures.entry(src).or_default() |= same;
                    }
                }
                now.insert(file.to_string(), sha);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return out.unknown(format!("读不了 {file}")),
        }
    }
    out.differ(&entry.chapters, &now);

    let (mut shas, mut gone, mut blind) = (BTreeMap::new(), Vec::new(), None);
    for (src, same) in pictures {
        match layout::local_path(&root, &src).and_then(|path| fs::read(path).map_err(|_| layout::UNREADABLE)) {
            Ok(bytes) => {
                shas.insert(src, sha256_hex(&bytes));
            }
            Err(layout::UNREADABLE) => blind = Some(format!("读不了 {src}")),
            // 排版时还在的才说删了
            Err(_) if same => gone.push(src),
            Err(_) => {}
        }
    }
    match &entry.pictures {
        // 有读不了的，少了哪张说不准
        Some(then) if blind.is_some() => {
            let then = then.iter().filter(|(src, _)| shas.contains_key(*src) || gone.contains(src)).map(|(src, sha)| (src.clone(), sha.clone())).collect();
            out.differ(&then, &shas);
        }
        Some(then) => out.differ(then, &shas),
        // 早先的没记图：原样在留底里的就是没换过
        None if !shas.is_empty() || !gone.is_empty() => {
            out.removed.extend(gone);
            let kept: BTreeSet<String> = record::read_pristine(dir, file).ok().flatten().filter(|_| !shas.is_empty()).and_then(|bytes| Package::read(&bytes).ok()).map(|package| {
                package.names().into_iter().filter(|name| name.starts_with("word/media/")).filter_map(|name| package.get(name)).map(sha256_hex).collect()
            }).unwrap_or_default();
            if shas.values().any(|sha| !kept.contains(sha)) {
                blind = Some(format!("v{version} 没记用了哪些图，图换没换过看不出"));
            }
        }
        None => {}
    }

    if let Some(then) = &entry.data {
        let own;
        let now = match seen.data {
            Some(data) => data,
            None => {
                own = outline.load_data(studio, scope, &mut problems);
                &own
            }
        };
        match now {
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
