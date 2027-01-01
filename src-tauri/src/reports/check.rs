//! `pith_report_check`：核对一份报告的数字；提交稿另外对照建它时的基准，开过送检轮次的再查只改标出的段。只读。不拿报告锁（拿锁会建 `.pith/`），不写、不改名任何文件，不调模型。

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use engine_word::Cancel;
use serde::Serialize;

use crate::Studio;

use super::against;
use super::base::{self, Opened};
use super::data::DataScope;
use super::layout::{self, OUTLINE, REFERENCES};
use super::metrics::{self, Data, Filler, Masked, Metrics};
use super::numbers::{self, Finding};
use super::word_state::{self, Newest, Untraced, WordState};
use super::{Names, Problem, Rejected, fork, newest, record, report_folder, round};

/// 一次最多交回几条
const MOST: usize = 100;
/// 排版结果里附几条手写数字
const REMIND: usize = 5;
/// 终稿后来改过的文件最多列几个
const DRIFTED: usize = 8;

#[derive(Debug, Serialize)]
pub(crate) struct Checked {
    pub(crate) folder: String,
    pub(crate) scope: &'static str,
    /// 数字核了没有、核了多少
    pub(crate) numbers: Numbers,
    /// 大纲里写的数据路径；没写、读不了是空
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) data: Option<String>,
    /// 这份数据现在的 SHA-256
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) sha256: Option<String>,
    /// 大纲里写的「验收」对没对上；没有数据可对的是空
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) acceptance: Option<Acceptance>,
    /// 最新的 Word 落没落后
    pub(crate) word: WordState,
    /// 拿来比数据的那一版 Word
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) version: Option<u64>,
    /// 提交稿拿来对照的基准；不是提交稿、基准坏了是空
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) base: Option<Origin>,
    /// 拿来查「只改标出的段」的送检轮次；没开过、还没有标出的清单是空
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) rounds: Option<Rounds>,
    pub(crate) total: usize,
    /// 从第几处起列（前面的跳过）；后面还有就给下次的 `offset`
    pub(crate) offset: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) next_offset: Option<usize>,
    pub(crate) truncated: bool,
    /// 每种几条
    pub(crate) counts: BTreeMap<&'static str, usize>,
    pub(crate) findings: Vec<Finding>,
    pub(crate) notices: Vec<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Origin {
    /// `Reports/<名>`
    pub(crate) from: String,
    pub(crate) at: String,
    /// `clean` 对照过没有要改的；`issues` 有
    pub(crate) status: &'static str,
}

/// 大纲里的「验收」和现在的数据
#[derive(Debug, Serialize)]
pub(crate) struct Acceptance {
    /// `match` 就是验收过的那份；`mismatch` 变过；`none` 没写；`invalid` 写法不对
    pub(crate) status: &'static str,
    /// 写着的那份的 SHA-256
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) expected: Option<String>,
}

pub(super) const NO_DATA: &str = "大纲.md 的头里没写「数据」，没有数据可对";
const BAD_DATA: &str = "「数据」指的文件用不了";
const PARTIAL: &str = "大纲或章节有问题，正文可能没读全";

/// 正文的数字核得怎么样。没核和核过没问题是两回事
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Numbers {
    /// `clean` 核过的没发现问题；`issues` 有要看的；`unchecked` 没核
    pub(crate) status: &'static str,
    /// 为什么没核
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) reason: Option<&'static str>,
    /// 正文该看的数字：占位符加手写的，年份、编号这些不算
    pub(crate) total: usize,
    /// 占位符填的
    pub(crate) filled: usize,
    /// 手写、和某个指标比出了结果的
    pub(crate) compared: usize,
    /// 剩下没核的
    pub(crate) unchecked: usize,
}

impl Numbers {
    /// `data`：没有数据可对是 `Err`（为什么）；`wrong`：有数字上的问题
    pub(super) fn new(data: Result<(), &'static str>, cover: layout::Covered, wrong: bool) -> Self {
        let (total, filled, compared) = (cover.slots + cover.hand.written, cover.filled, cover.hand.compared);
        let data = data.and(if !wrong && total > 0 && filled + compared == 0 { Err("没有一个数和数据对上过") } else { Ok(()) });
        Self {
            status: match data { Err(_) => "unchecked", Ok(()) if wrong => "issues", Ok(()) => "clean" },
            reason: data.err(), total, filled, compared, unchecked: total.saturating_sub(filled + compared),
        }
    }

    /// 「正文 12 个数：……」
    fn covered(&self) -> String {
        if self.total == 0 {
            return "正文里没有要核的数。".into();
        }
        let rest = match self.unchecked {
            0 => String::new(),
            n => format!("，没核 {n} 个，不算通过"),
        };
        format!("正文 {} 个数：占位符填的 {} 个，手写比过的 {} 个{rest}。", self.total, self.filled, self.compared)
    }

    /// 第一句。`found`：几处、各是什么
    pub(crate) fn text(&self, found: &str) -> String {
        let covered = self.covered();
        let also = if found.is_empty() { String::new() } else { format!("另有 {found}。") };
        match (self.status, self.reason) {
            ("issues", _) => format!("数字有{}{found}。{covered}", if found.starts_with(|c: char| c.is_ascii_digit()) { " " } else { "" }),
            ("unchecked", why) => format!("数字没核：{}。{covered}{also}", why.unwrap_or_default()),
            _ if self.unchecked > 0 => format!("核到的数字没发现问题，但没核全。{covered}"),
            _ => format!("数字核过，没发现问题。{covered}"),
        }
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct Rounds {
    /// 拿来比的送检版在哪一轮：`rounds/<轮次>`
    pub(crate) path: String,
    /// 它是哪一版 Word
    pub(crate) version: u64,
    /// 几家合起来标出几段
    pub(crate) marked: usize,
    /// 每家的报告
    pub(crate) reports: Vec<round::Used>,
    /// `clean` 只改了标出的；`issues` 没标出的也动过
    pub(crate) status: &'static str,
}

/// 只提醒、不算要改的：多出来的引用（终稿也该补）、多出来但终稿别处有的数和占位符、站主自己要改的没标出的段、
/// 建提交稿以后变了的数（重新通读）
const MOVED: &str = "moved";
const REMINDERS: [&str; 4] = ["cite_added", "borrowed", "kept", MOVED];
/// 报告没标出、和送检版不一样的，要改
const UNMARKED: &str = "unmarked";
/// 对照基准才有、要改的几种
const AGAINST: [&str; 4] = ["lost", "extra", "paragraph", "frozen"];
/// 数据在验收以后变过
const UNACCEPTED: &str = "unaccepted";

/// 数字上的问题：不是对照基准、送检版的，也不是只提醒的
fn about_numbers(kind: &str) -> bool {
    !AGAINST.contains(&kind) && !REMINDERS.contains(&kind) && kind != UNMARKED
}

impl Checked {
    /// 给模型看的字
    pub(crate) fn text(&self) -> String {
        let count = |kind: &str| self.counts.get(kind).copied().unwrap_or_default();
        // 「3 处要看：抄错 1、该绑没绑 2」；一处没有是空的
        let listed = |kinds: &dyn Fn(&str) -> bool| {
            let found: Vec<(&str, usize)> = self.counts.iter().filter(|(kind, _)| kinds(kind)).map(|(kind, n)| (*kind, *n)).collect();
            let all: usize = found.iter().map(|(_, n)| n).sum();
            let each: Vec<String> = found.iter().map(|(kind, n)| format!("{} {n}", numbers::kind_name(kind))).collect();
            if all == 0 { String::new() } else { format!("{all} 处要看：{}", each.join("、")) }
        };
        let mut out = self.numbers.text(&listed(&about_numbers));
        if let Some(base) = &self.base {
            let found = listed(&|kind| AGAINST.contains(&kind));
            let said = if found.is_empty() { "没有问题".into() } else { format!("有 {found}") };
            out.push_str(&format!("\n对照 {}（{} 建）：{said}。", base.from, crate::text::local_day(&base.at)));
        }
        if let Some(rounds) = &self.rounds {
            let reports: Vec<String> = rounds.reports.iter().map(|used| format!("{}（{}，v{}）", used.path, used.platform, used.version)).collect();
            let sent = if rounds.reports.iter().any(|used| used.path == rounds.path) { String::new() } else { format!("，和 {} 的送检版比", rounds.path) };
            let found = match count(UNMARKED) { 0 => "没标出的没有要改回去的".into(), n => format!("没标出的改了 {n} 处") };
            out.push_str(&format!("\n照 {}查只改标出的段{sent}：标出 {} 段，{found}。", reports.join("、"), rounds.marked));
        }
        let reminded: Vec<String> = REMINDERS.into_iter().filter(|kind| count(kind) > 0).map(|kind| format!("{} {} 处", numbers::kind_name(kind), count(kind))).collect();
        if !reminded.is_empty() {
            out.push_str(&format!("\n另有{}，只是提醒，不算错。", reminded.join("、")));
        }
        out.push_str(&format!("\n{}", self.word.line()));
        for finding in &self.findings {
            let quote = if finding.excerpt.is_empty() { String::new() } else { format!("原文：{}", finding.excerpt) };
            out.push_str(&format!("\n- [{}] {}{}{quote}", numbers::kind_name(finding.kind), place(&finding.file, finding.line), finding.message));
        }
        if let Some(next) = self.next_offset {
            out.push_str(&format!("\n列了第 {} 到 {next} 处，还有 {} 处：offset 填 {next} 接着看。", self.offset + 1, self.total - next));
        } else if self.offset > 0 {
            out.push_str(&format!("\n从第 {} 处起列完了。", self.offset + 1));
        }
        for notice in &self.notices {
            out.push_str(&format!("\n{notice}"));
        }
        out
    }

    /// 少列一半（放不进这次对话的单份上限时）
    pub(crate) fn halve(&mut self) {
        self.cut(self.findings.len().div_ceil(2));
    }

    fn cut(&mut self, most: usize) {
        self.findings.truncate(most);
        let next = self.offset + self.findings.len();
        self.next_offset = (next < self.total && !self.findings.is_empty()).then_some(next);
        self.truncated = self.next_offset.is_some();
    }
}

fn place(file: &str, line: usize) -> String {
    if line == 0 { format!("{file}：") } else { format!("{file}:{line}：") }
}

/// 排版结果里附的提醒：几条手写的数字、一共几处
pub(super) fn reminders(found: &[Finding]) -> Vec<String> {
    if found.is_empty() {
        return Vec::new();
    }
    let head = format!("手写的数字有 {} 处要核对，用 pith_report_check 看全部。", found.len());
    std::iter::once(head).chain(found.iter().take(REMIND).map(|f| format!("{}{}", place(&f.file, f.line), f.message))).collect()
}

/// `now` 是稿子现在的字：和基准、送检版不一样的地方
fn against_base(dir: &Path, now: &against::Side<'_>, base: &Opened, sent: Option<&against::Sent>) -> against::Compared {
    let mut out = against::compare(&base.side(), now, &base.base.terms, sent);
    for (file, sha256) in base.base.files.iter().filter(|(file, _)| !base.base.is_text(file)) {
        let message = match base::sha(&dir.join(file)) {
            Some(now) if now == *sha256 => continue,
            Some(_) => "和基准里的不是同一张图，换回原来的。",
            None => "基准里有这张图，现在没了，放回来。",
        };
        out.findings.push(Finding {
            kind: "frozen", file: file.clone(), line: 0, excerpt: String::new(), message: message.into(), key: None, expect: None, write: None,
        });
    }
    out
}

/// 稿子用到的数，填出来和建提交稿时不一样的（`now`：`键` 或 `键|值` → 现在填的；`lost`：填不了的 → 为什么）
fn moved(base: &Opened, now: &BTreeMap<String, String>, lost: &BTreeMap<String, &'static str>) -> Vec<String> {
    let Some(old) = base.data.as_deref().and_then(|data| metrics::parse(data).ok()) else { return Vec::new() };
    let mut said: Vec<(&str, String)> = now.iter().filter_map(|(slot, now)| {
        let key = slot.strip_suffix("|值").unwrap_or(slot);
        match metrics::shown_now(&old, slot) {
            Some(was) if was == *now => None,
            Some(was) => Some((key, format!("「{key}」从「{was}」变成「{now}」"))),
            None => Some((key, format!("「{key}」原来没有，现在是「{now}」"))),
        }
    }).chain(lost.iter().filter_map(|(slot, why)| {
        let key = slot.strip_suffix("|值").unwrap_or(slot);
        Some((key, format!("「{key}」原来是「{}」，{why}", metrics::shown_now(&old, slot)?)))
    })).collect();
    said.dedup_by_key(|(key, _)| *key);
    said.into_iter().map(|(_, line)| line).collect()
}

/// 排提交稿时的提醒：排进去的这一稿（`now`）对照基准、送检版有几处要改，这次填的数哪些和建的时候不一样。不是提交稿、都对得上是空的
pub(super) fn base_reminders(root: &Path, now: &against::Side<'_>, data: Option<&record::DataRecord>) -> Vec<String> {
    let base = match base::open(root) {
        None => return Vec::new(),
        Some(Ok(base)) => base,
        Some(Err(why)) => return vec![format!("{why}。")],
    };
    let latest = round::latest(root, &mut Vec::new());
    let found = against_base(root, now, &base, latest.as_ref().map(|latest| &latest.sent));
    let unmarked = found.findings.iter().filter(|finding| finding.kind == UNMARKED).count();
    let count = found.findings.iter().filter(|finding| !REMINDERS.contains(&finding.kind)).count() - unmarked;
    let moved = data.map(|data| moved(&base, &data.filled, &BTreeMap::new())).unwrap_or_default();
    let more = if moved.len() > REMIND { format!(" 等 {} 个（pith_report_check 列全部）", moved.len()) } else { String::new() };
    let moved = (!moved.is_empty()).then(|| format!("数据在建提交稿以后变过：{}{more}，请重新通读。", moved[..moved.len().min(REMIND)].join("、")));
    (count > 0).then(|| format!("对照基准有 {count} 处要改，用 pith_report_check 看。")).into_iter()
        .chain((unmarked > 0).then(|| format!("报告没标出的有 {unmarked} 处和送检版不一样，用 pith_report_check 看。")))
        .chain(moved).collect()
}

/// 最新一版 Word 站主改过没读回、正开着、没法核对；只读，规矩同排版前那一遍
fn unread(dir: &Path, name: &str) -> Option<String> {
    let peeked = record::peek(dir);
    let bad = peeked.as_ref().err().copied();
    let mut known = peeked.ok().flatten().unwrap_or_default();
    let checked = record::check_before_typeset(dir, name, &mut known, &Cancel::default())
        .and_then(|()| newest(dir, Names { name, record: &known }));
    let why = match checked {
        Err(Rejected::Edited(v)) => return Some(format!("v{v} 站主在 Word 里改过，还没读回。")),
        Err(Rejected::Locked(v)) => return Some(format!("v{v} 正在 Word 里开着，看不出改没改过。")),
        Err(Rejected::Refused(why) | Rejected::Failed(why)) => why,
        Err(_) => "读不了。".into(),
        Ok(_) if bad.is_some() => format!("{}。", bad?),
        Ok(Some((v, _))) if known.get(v).is_none() => format!("v{v} 没有记录和留底。"),
        Ok(_) => return None,
    };
    Some(format!("Word 没法核对改没改过：{why}"))
}

/// 对照时一并说的：终稿、数据后来变没变，术语写没写。`filler` 填过一遍稿子
fn since_base(studio: &Studio, opened: &Opened, data: &Data, filler: &Filler<'_>, findings: &mut Vec<Finding>, notices: &mut Vec<String>) {
    let base = &opened.base;
    let day = crate::text::local_day(&base.at);
    if let Ok((name, dir)) = report_folder(studio, &base.from, false)
        && let Some(unread) = unread(&dir, name)
    {
        notices.push(format!("终稿 {} 的 {unread}", base.from));
    }
    match fork::drifted(studio, base) {
        None => notices.push(format!("终稿 {} 不在了，照 {day} 的基准比。", base.from)),
        Some(files) if !files.is_empty() => {
            let more = if files.len() > DRIFTED { format!(" 等 {} 个文件", files.len()) } else { String::new() };
            let files = files[..files.len().min(DRIFTED)].join("、");
            notices.push(format!("终稿 {} 在 {day} 以后改过：{files}{more}。这里照旧拿基准比，要跟上得自己挪过来。", base.from));
        }
        Some(_) => {}
    }
    if let (Some(then), Some(now)) = (&base.data, data.ready())
        && then.sha256 != now.sha256
    {
        let moved = moved(opened, &filler.used, &filler.lost);
        let said = if moved.is_empty() { "稿子用到的数都没变".into() } else { format!("稿子用到的数变了 {} 个，逐条在「数据变过」里，请重新通读", moved.len()) };
        notices.push(format!("数据文件和建提交稿时的不一样了（{}）：{said}。", now.path));
        // 逐条进结果，多了能翻页
        findings.extend(moved.into_iter().map(|message| Finding {
            kind: MOVED, file: now.path.clone(), line: 0, excerpt: String::new(), message: format!("{message}。"), key: None, expect: None, write: None,
        }));
    }
    if base.terms.is_empty() {
        notices.push("基准的大纲头里没写「术语」，没核对术语有没有丢。".into());
    }
}

/// `offset`：前面的跳过几处
pub(crate) fn run(studio: &Studio, scope: &DataScope, folder: &str, offset: usize) -> Result<Checked, Rejected> {
    let (name, dir) = report_folder(studio, folder, false)?;
    let root = dir.canonicalize().map_err(|_| Rejected::Failed("读不了报告文件夹。".into()))?;
    let mut findings = Vec::new();
    let mut notices = Vec::new();

    let mut problems = Vec::new();
    let outline_md = layout::read_optional(&root, OUTLINE, "layout", &mut problems);
    let outline = layout::outline(&root, outline_md.as_deref(), &mut problems);
    // 章没读全的，核到的没问题也不能说核过了
    let mut partial = problems.iter().any(|problem| problem.unread);
    let data = outline.load_data(studio, scope, &mut problems);
    let refs = layout::read_optional(&root, REFERENCES, "cite", &mut problems);
    if let Some(refs) = &refs {
        metrics::forbid(refs, 1, REFERENCES, "参考文献里", &mut problems);
        take(&mut problems, &mut findings, &mut notices, REFERENCES, refs);
    }
    take(&mut problems, &mut findings, &mut notices, OUTLINE, outline_md.as_deref().unwrap_or_default());

    let acceptance = accepted(&outline, &data, outline_md.as_deref().unwrap_or_default(), &mut findings, &mut notices);

    let blank = Metrics::new();
    let names = numbers::Names::new(data.ready().map_or(&blank, |loaded| &loaded.metrics));
    let mut hand = numbers::Cover::default();
    let mut filler = Filler::new(&data);
    let mut chapters = Vec::new();
    for (file, path) in outline.chapters() {
        let Ok(md) = fs::read_to_string(path) else {
            notices.push(format!("读不了 {file}，没核对。"));
            partial = true;
            continue;
        };
        let masked = Masked::new(&md);
        let events = layout::events(&masked.text);
        let mut here = Vec::new();
        filler.scan(&masked, &events, file, &mut problems, &mut notices);
        layout::dropped(&masked, &events, file, &mut problems);
        layout::walled(&masked, &events, file, &mut problems);
        partial |= problems.iter().any(|problem| problem.unread);
        take(&mut problems, &mut here, &mut notices, file, &md);
        let (found, cover) = numbers::check(&masked, &events, file, &names);
        here.extend(found);
        hand += cover;
        here.sort_by_key(|finding| finding.line);
        findings.extend(here);
        chapters.push((file.to_string(), md));
    }
    let newest = word_state::Newest::find(&dir, name);
    let version = outdated(&newest, &data, &mut findings, &mut notices);
    notices.extend(unread(&dir, name));

    let (mut origin, mut rounds) = (None, None);
    match base::open(&root) {
        None => {}
        Some(Err(why)) => notices.push(format!("{why}。")),
        Some(Ok(base)) => {
            let latest = round::latest(&root, &mut notices);
            let now = against::Side {
                outline: outline_md.as_deref(), references: refs.as_deref(),
                chapters: chapters.iter().map(|(file, md)| (file.as_str(), md.as_str())).collect(),
            };
            let found = against_base(&root, &now, &base, latest.as_ref().map(|latest| &latest.sent));
            // 对不上基准的在前；只提醒的在最后，列不下时先省它
            let (added, wrong): (Vec<_>, Vec<_>) = found.findings.into_iter().partition(|finding| REMINDERS.contains(&finding.kind));
            rounds = latest.filter(|latest| !latest.used.is_empty()).map(|latest| Rounds { path: latest.path, version: latest.version, marked: latest.marked, reports: latest.used,
                // 站主点头留着的不算
                status: if wrong.iter().any(|finding| finding.kind == UNMARKED) { "issues" } else { "clean" },
            });
            if let Some(rounds) = &rounds && wrong.iter().any(|finding| finding.kind == UNMARKED) {
                let place = &rounds.path;
                notices.push(format!("没标出的照 {place}/sent/ 里的改回去；站主点头要改的，在 {place}/changes.json 里记一条 owner: true，行号用送检版的。"));
            }
            let status = if wrong.iter().any(|finding| AGAINST.contains(&finding.kind)) { "issues" } else { "clean" };
            findings.splice(..0, wrong);
            findings.extend(added);
            notices.extend(found.notices);
            since_base(studio, &base, &data, &filler, &mut findings, &mut notices);
            origin = Some(Origin { from: base.base.from, at: base.base.at, status });
        }
    }

    let mut counts = BTreeMap::new();
    for finding in &findings {
        *counts.entry(finding.kind).or_default() += 1;
    }
    let texts = [(OUTLINE, outline_md.as_deref()), (REFERENCES, refs.as_deref())].into_iter().filter_map(|(file, md)| Some((file, md?)))
        .chain(chapters.iter().map(|(file, md)| (file.as_str(), md.as_str()))).collect();
    let word = word_state::judge(studio, scope, name, &dir, &newest, &word_state::Seen { outline: Some(&outline), data: Some(&data), texts });
    let ready = match &data { Data::Ready(_) => Ok(()), Data::None => Err(NO_DATA), Data::Bad => Err(BAD_DATA) };
    let cover = layout::Covered { slots: filler.slots, filled: filler.filled, hand };
    let wrong = counts.keys().any(|kind| about_numbers(kind));
    let numbers = Numbers::new(ready.and(if partial && !wrong { Err(PARTIAL) } else { Ok(()) }), cover, wrong);
    let total = findings.len();
    let offset = offset.min(total);
    let mut out = Checked {
        folder: format!("Reports/{name}"), scope: "numbers", numbers,
        data: data.ready().map(|loaded| loaded.path.clone()),
        sha256: data.ready().map(|loaded| loaded.sha256.clone()),
        acceptance, word,
        version, base: origin, rounds, total, offset, next_offset: None, truncated: false, counts, findings: findings.split_off(offset), notices,
    };
    out.cut(MOST);
    Ok(out)
}

/// 大纲里的「验收」和现在的数据对一下；变过的算一处问题。没有数据可对是 `None`
fn accepted(outline: &layout::Outline, data: &Data, outline_md: &str, findings: &mut Vec<Finding>, notices: &mut Vec<String>) -> Option<Acceptance> {
    let Some(now) = data.ready() else {
        if let Some((line, _)) = &outline.accepted {
            notices.push(format!("{}写了「验收」，可没有读得了的数据，没对。", place(OUTLINE, *line)));
        }
        return None;
    };
    let (status, expected) = match &outline.accepted {
        None => {
            notices.push("没有验收记录：大纲.md 的头里没写「验收」，说不准数据是不是站主验收过的那份。".into());
            ("none", None)
        }
        // 写法的问题已经列出
        Some((_, None)) => ("invalid", None),
        Some((line, Some(expected))) => match outline.unaccepted(data) {
            None => ("match", Some(expected.clone())),
            Some(message) => {
                let excerpt = outline_md.lines().nth(line.wrapping_sub(1)).map(numbers::clip).unwrap_or_default();
                findings.push(Finding {
                    kind: UNACCEPTED, file: OUTLINE.into(), line: *line, excerpt, message, key: None, expect: Some(now.sha256.clone()), write: None,
                });
                ("mismatch", Some(expected.clone()))
            }
        },
    };
    Some(Acceptance { status, expected })
}

/// 排版那边的问题换成核对结果；和数字无关的（缺章、标题跳级）只说一声
fn take(problems: &mut Vec<Problem>, findings: &mut Vec<Finding>, notices: &mut Vec<String>, file: &str, text: &str) {
    for problem in problems.drain(..) {
        let Problem { file: at, line, kind, message, key, .. } = problem;
        if !matches!(kind, "placeholder" | "simulated" | "data") {
            notices.push(format!("{}{message}", place(&at, line)));
            continue;
        }
        let excerpt = if at == file { text.lines().nth(line.wrapping_sub(1)).map(numbers::clip).unwrap_or_default() } else { String::new() };
        findings.push(Finding { kind, file: at, line, excerpt, message, key, expect: None, write: None });
    }
}

/// 最新一版 Word 填的数和现在的数据比。交回比的是哪一版
fn outdated(newest: &Result<Option<Newest>, Rejected>, data: &Data, findings: &mut Vec<Finding>, notices: &mut Vec<String>) -> Option<u64> {
    let Newest { version: latest, file, origin } = match newest {
        Ok(found) => found.as_ref()?,
        Err(_) => {
            notices.push("最新一版 Word 定不下是哪份，没和数据比。".into());
            return None;
        }
    };
    // 站主另存的那版没有记录：数是从原稿来的，原稿照读回的认法
    let origin = match origin {
        Ok(origin) => origin.as_ref(),
        Err(Untraced::Record(why)) => {
            notices.push(format!("{why}，没法和 v{latest} 比数据。"));
            return None;
        }
        Err(Untraced::Source) => {
            notices.push(format!("找不准 v{latest} 的原稿，没和数据比。"));
            return None;
        }
    };
    let Some(entry) = origin.map(|origin| &origin.entry).filter(|entry| !entry.typeset_at.is_empty()) else {
        if data.ready().is_some() {
            notices.push(format!("v{latest} 没有排版记录，没法比是不是旧数据。"));
        }
        return None;
    };
    let Some(used) = entry.data.as_ref() else {
        if data.ready().is_some() {
            notices.push(format!("v{latest} 没记下排版时用的数据，没法比是不是旧的。"));
        }
        return None;
    };
    if let Some(from) = &entry.pristine_from {
        notices.push(format!("v{latest} 是另存的，照 {from} 用的数据比。"));
    }
    let Some(now) = data.ready() else {
        if matches!(data, Data::None) {
            notices.push(format!("v{latest} 排版时用了数据 {}，现在大纲里没写。", used.path));
        }
        return Some(*latest);
    };
    if now.sha256 != used.sha256 {
        for (slot, old) in &used.filled {
            let key = slot.strip_suffix("|值").unwrap_or(slot);
            let new = metrics::shown_now(&now.metrics, slot);
            if new.as_ref() == Some(old) {
                continue;
            }
            let message = match &new {
                Some(new) => format!("v{latest} 里「{key}」是「{old}」，现在的数据是「{new}」，重新排版。"),
                None => format!("v{latest} 里「{key}」是「{old}」，现在的数据里没有这个键了。"),
            };
            findings.push(Finding {
                kind: "outdated", file: file.clone(), line: 0, excerpt: String::new(), message,
                key: Some(key.into()), expect: new, write: None,
            });
        }
    }
    Some(*latest)
}
