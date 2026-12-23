//! 无窗口的检查器：写进去之前先把实验跑一遍。
//! 这里是父进程那一半：排要跑的用例、起子进程（`--lab-check`，见 [`super::child`]）、盯时间和内存、判底线。

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::jsc::CANVAS;
use super::spec::{Case, Kind, Op, Range, Scalar, Spec, TOL, Values};

/// 检查的规矩变了就加一（运行器、白名单变了不用，它们的内容算在 [`version`] 里）
const RULES: u32 = 1;
pub(super) const SPEC: &str = "spec.json";

/// 一个用例最多跑多久
const CASE: Duration = Duration::from_secs(3);
/// 整份最多跑多久
const ALL: Duration = Duration::from_secs(25);
/// 子进程起来、说第一句话
const HELLO: Duration = Duration::from_secs(10);
/// 等别的检查让出位置
const QUEUE: Duration = Duration::from_secs(40);
const TICK: Duration = Duration::from_millis(50);
/// 物理占用超过就结束它（每 50 毫秒看一次，不是硬上限）
const MEMORY: u64 = 600 * 1024 * 1024;
/// 同一个数据目录（App 和各个 MCP 进程合起来）最多几个检查一起跑
const SLOTS: usize = 2;
/// 一行、全部输出的上限
const LINE: u64 = 4 * 1024 * 1024;
const OUTPUT: usize = 64 * 1024 * 1024;
/// 推演型全部用例合起来最多跑几轮
const TURNS: u32 = 30_000;
/// 一次最多列几处
const MOST: usize = 30;

/// 检查器的版本：规矩、运行器、白名单任何一样变了都不同
pub(super) fn version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| format!("{RULES}-{}", &super::sha(&[super::RUNNER, include_str!("../../../src/lab/svg.json")])[..12]))
}

/// 一处问题
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Problem {
    /// `spec.json` 或 `canvas.js`
    pub file: String,
    /// 第几行，不知道是 0
    pub line: u32,
    pub message: String,
}

impl Problem {
    pub(super) fn spec(message: impl Into<String>) -> Self {
        Self { file: SPEC.into(), line: 0, message: message.into() }
    }
    pub(super) fn canvas(line: u32, message: impl Into<String>) -> Self {
        Self { file: CANVAS.into(), line, message: message.into() }
    }
}

/// 检查结果。`problems` 空就是过了
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Report {
    pub problems: Vec<Problem>,
    /// 不挡，但值得看一眼的
    pub notices: Vec<String>,
}

pub(super) struct Verdict {
    pub report: Report,
    /// 同样的两份再查还是这样（超时、崩了的不算）
    pub settled: bool,
}

/// 没查成（和实验写得对不对无关）
#[derive(Debug, PartialEq)]
pub(crate) enum Refused {
    /// 别的检查一直没让出位置
    Busy,
    /// Pith 更新过，这个进程还是旧的
    Outdated,
    /// 站主点了停
    Stopped,
    Failed(String),
}

// ---------------- 和子进程说的话（一行一条，前面带这次的记号） ----------------

#[derive(Serialize, Deserialize)]
pub(super) struct Job {
    pub version: String,
    pub token: String,
    pub canvas: String,
    pub seed: u32,
    pub rounds: bool,
    pub shots: Vec<Shot>,
}

/// 一组参数跑一遍，看其中几处
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Shot {
    pub values: String,
    pub step: usize,
    /// 照轮次从小到大；调参、分步型只有一处（第 0 轮）
    pub looks: Vec<Look>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Look {
    pub round: u32,
    /// 要从 `state` 里取的路径
    pub wants: Vec<String>,
}

#[derive(Serialize, Deserialize)]
pub(super) enum Said {
    Ready { version: String },
    /// 要载入代码（`None`）、要跑第几个用例
    Start(Option<usize>),
    Done { shot: usize, seen: Vec<Seen>, wrong: Vec<Wrong> },
    /// 载不进来，后面不跑了
    Broken(Vec<Wrong>),
    End,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Wrong {
    pub line: u32,
    pub message: String,
}

/// 看到的一处
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub(super) struct Seen {
    pub round: u32,
    /// 画出来的（连同铺底）的摘要
    pub picture: String,
    pub marks: Vec<String>,
    pub sets: Vec<(String, String)>,
    pub drags: Vec<String>,
    /// 路径 → 取到的
    pub found: BTreeMap<String, Found>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) enum Found {
    Num(f64),
    Bool(bool),
    Text(String),
    Null,
    /// 一组数：几个、合计
    Numbers(usize, f64),
    /// 别的数组、对象
    Other(String),
    Missing(String),
}

// ---------------- 排用例 ----------------

#[derive(Default)]
struct Plan {
    shots: Vec<Shot>,
    /// 每个用例是为了什么跑的（第一个理由，报错时说）
    why: Vec<String>,
    /// 找一样的用，排完就没用了
    index: BTreeMap<(String, usize), usize>,
}

impl Plan {
    /// 要看这组参数、这一步、这一轮；一样的并成一个
    fn look(&mut self, spec: &Spec, given: &Values, step: Option<usize>, round: u32, wants: &[&str], why: impl Fn() -> String) -> (usize, u32) {
        let values = serde_json::to_string(&spec.values(given, step)).expect("参数能写成 JSON");
        let step = step.unwrap_or(0);
        let at = *self.index.entry((values.clone(), step)).or_insert_with(|| {
            self.shots.push(Shot { values, step, looks: Vec::new() });
            self.why.push(why());
            self.shots.len() - 1
        });
        let looks = &mut self.shots[at].looks;
        let i = looks.binary_search_by_key(&round, |l| l.round).unwrap_or_else(|i| {
            looks.insert(i, Look { round, wants: Vec::new() });
            i
        });
        for want in wants {
            if !looks[i].wants.iter().any(|w| w == want) {
                looks[i].wants.push((*want).into());
            }
        }
        (at, round)
    }
}

/// 一个参数各个取值画出来的，按比较的场合分组（同一步里比）
struct Trial {
    param: String,
    groups: Vec<Vec<(usize, u32)>>,
}

/// 一个底线用例要看的几处；扫一个参数的有好几处
struct Judged<'a> {
    at: String,
    rule: &'a str,
    case: &'a Case,
    looks: Vec<(usize, u32)>,
}

struct Layout<'a> {
    plan: Plan,
    steps: Vec<(usize, u32)>,
    trials: Vec<Trial>,
    judged: Vec<Judged<'a>>,
}

fn say_values(values: &Values) -> String {
    if values.0.is_empty() {
        return "默认值".into();
    }
    values.0.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("、")
}

fn layout(spec: &Spec) -> Layout<'_> {
    let mut plan = Plan::default();
    let none = Values::default();
    let last = (spec.kind == Kind::Steps).then(|| spec.steps.len() - 1);
    let usual = spec.rounds.as_ref().map_or(0, |r| r.default);

    let mut steps = Vec::new();
    if spec.kind == Kind::Steps {
        for i in 0..spec.steps.len() {
            steps.push(plan.look(spec, &none, Some(i), 0, &[], || format!("第 {} 步", i + 1)));
        }
    } else {
        plan.look(spec, &none, None, usual, &[], || "默认值".into());
    }
    if let Some(rounds) = &spec.rounds {
        for round in [0, rounds.max] {
            plan.look(spec, &none, None, round, &[], || "默认值".into());
        }
    }
    for preset in &spec.presets {
        plan.look(spec, &preset.values, last, usual, &[], || format!("预设「{}」", preset.label));
    }

    let mut trials = Vec::new();
    for param in &spec.params {
        // 分步型：在没盖住它的各步里都试，参数多时只挑几步
        let mut places: Vec<Option<usize>> = vec![None];
        if spec.kind == Kind::Steps {
            let open: Vec<usize> = (0..spec.steps.len()).filter(|i| spec.steps[*i].values.get(&param.id).is_none()).collect();
            let most = (60 / spec.params.len() as u32).max(2);
            places = if open.is_empty() { Vec::new() } else {
                Range::spread(0, open.len() as u32 - 1, most).into_iter().map(|k| Some(open[k as usize])).collect()
            };
        }
        let groups = places.into_iter().map(|place| param.spots().into_iter().map(|spot| {
            let values = Values(vec![(param.id.clone(), spot)]);
            plan.look(spec, &values, place, usual, &[], || say_values(&values))
        }).collect()).collect();
        trials.push(Trial { param: param.id.clone(), groups });
    }

    let mut judged = Vec::new();
    for (i, invariant) in spec.invariants.iter().enumerate() {
        for (j, case) in invariant.cases.iter().enumerate() {
            let step = case.step.or(last);
            let round = case.round.unwrap_or(usual);
            let sweep = case.param.as_deref().and_then(|id| spec.param(id)).and_then(|p| Some((p.id.clone(), p.range()?)));
            let sets: Vec<Values> = match sweep {
                Some((id, range)) => {
                    let end = |n: Option<f64>, or: u32| n.and_then(|n| range.notch(n)).unwrap_or(or);
                    Range::spread(end(case.from, 0), end(case.to, range.last()), 9).into_iter()
                        .map(|k| case.values.clone().over(&Values(vec![(id.clone(), Scalar::Num(range.at(k)))]))).collect()
                }
                None => vec![case.values.clone()],
            };
            let looks = sets.iter().map(|values| plan.look(spec, values, step, round, &case.wants(), || say_values(values))).collect();
            judged.push(Judged { at: format!("invariants.{i}.cases.{j}"), rule: &invariant.rule, case, looks });
        }
    }
    Layout { plan, steps, trials, judged }
}

// ---------------- 判 ----------------

/// 跑完的用例：看到的几处；`None` 是没跑到
type Seens = Vec<Option<Vec<Seen>>>;

fn at(seens: &Seens, (shot, round): (usize, u32)) -> Option<&Seen> {
    seens[shot].as_ref()?.iter().find(|s| s.round == round)
}

fn num(seen: &Seen, path: &str) -> Result<f64, String> {
    match seen.found.get(path) {
        Some(Found::Num(n)) => Ok(*n),
        Some(other) => Err(format!("{path} {}，要是一个数", say_found(other))),
        None => Err(format!("没取到 {path}")),
    }
}

fn say_found(found: &Found) -> String {
    match found {
        Found::Num(n) => format!("是 {n}"),
        Found::Bool(b) => format!("是 {b}"),
        Found::Text(t) if t.chars().count() > 80 => format!("是「{}…」", t.chars().take(80).collect::<String>()),
        Found::Text(t) => format!("是「{t}」"),
        Found::Null => "是 null".into(),
        Found::Numbers(n, _) => format!("是 {n} 个数的数组"),
        Found::Other(what) => format!("是{what}"),
        Found::Missing(why) => why.clone(),
    }
}

/// 一个用例过没过，没过交回怎么回事
fn judge(case: &Case, seen: &[&Seen]) -> Result<(), String> {
    let first = seen[0];
    let path = case.path.as_deref().unwrap_or_default();
    // 右边：写死的值，或另一个路径
    let right = || match (&case.value, &case.than) {
        (Some(Scalar::Num(n)), _) => Ok((*n, n.to_string())),
        (_, Some(than)) => num(first, than).map(|n| (n, format!("{than}（{n}）"))),
        _ => Err("没有可比的数".to_string()),
    };
    let compare = |good: fn(f64, f64) -> bool, word: &str| {
        let (left, (right, shown)) = (num(first, path)?, right()?);
        if good(left, right) { Ok(()) } else { Err(format!("{path} 是 {left}，要{word} {shown}")) }
    };
    match case.op {
        Op::Eq => {
            let left = first.found.get(path).ok_or("没取到")?;
            let same = |right: &Found| if left == right { Ok(()) } else {
                let loose = matches!((left, right), (Found::Num(a), Found::Num(b)) if (a - b).abs() <= 1e-6);
                let hint = if loose { "，只差在浮点尾数，用 approx" } else { "" };
                Err(format!("{path} {}，要等于的那个{}{hint}", say_found(left), say_found(right)))
            };
            match (&case.value, &case.than) {
                _ if matches!(left, Found::Missing(_)) => Err(say_found(left)),
                (Some(Scalar::Num(n)), _) => same(&Found::Num(*n)),
                (Some(Scalar::Bool(b)), _) => same(&Found::Bool(*b)),
                (Some(Scalar::Text(t)), _) => same(&Found::Text(t.clone())),
                (_, Some(than)) => match first.found.get(than) {
                    Some(right @ (Found::Num(_) | Found::Bool(_) | Found::Text(_) | Found::Null)) => same(right),
                    Some(other) => Err(format!("{than} {}，没法比", say_found(other))),
                    None => Err(format!("没取到 {than}")),
                },
                _ => Err("没有可比的值".into()),
            }
        }
        Op::Gt => compare(|a, b| a > b, "大于"),
        Op::Gte => compare(|a, b| a >= b, "不小于"),
        Op::Lt => compare(|a, b| a < b, "小于"),
        Op::Lte => compare(|a, b| a <= b, "不大于"),
        Op::Approx => {
            let (left, (right, shown)) = (num(first, path)?, right()?);
            let tol = case.tol.unwrap_or(TOL);
            if (left - right).abs() <= tol { Ok(()) } else { Err(format!("{path} 是 {left}，要约等于 {shown}，容差 {tol}")) }
        }
        Op::Between => {
            let (n, min, max) = (num(first, path)?, case.min.unwrap_or(f64::MIN), case.max.unwrap_or(f64::MAX));
            if (min..=max).contains(&n) { Ok(()) } else { Err(format!("{path} 是 {n}，要在 {min} 到 {max} 之间")) }
        }
        Op::Sum => {
            let (total, shown) = if case.paths.is_empty() {
                match first.found.get(path) {
                    Some(Found::Numbers(_, total)) => (*total, path.to_string()),
                    Some(other) => return Err(format!("{path} {}，要是一组数", say_found(other))),
                    None => return Err(format!("没取到 {path}")),
                }
            } else {
                (case.paths.iter().map(|p| num(first, p)).sum::<Result<f64, _>>()?, case.paths.join(" + "))
            };
            let (right, want) = right()?;
            let tol = case.tol.unwrap_or(TOL);
            if (total - right).abs() <= tol { Ok(()) } else { Err(format!("{shown} 合计 {total}，要约等于 {want}，容差 {tol}")) }
        }
        Op::Rises | Op::Falls => {
            let param = case.param.as_deref().unwrap_or_default();
            let values = seen.iter().map(|s| num(s, path)).collect::<Result<Vec<_>, _>>()?;
            let (sign, word) = if case.op == Op::Rises { (1.0, "升") } else { (-1.0, "降") };
            // 相邻两个比，差得比浮点尾数还小的算一样
            let gain = |a: f64, b: f64| if (b - a).abs() <= 1e-12 * a.abs().max(b.abs()).max(1.0) { 0.0 } else { (b - a) * sign };
            let shown = || values.iter().map(|v| format!("{:.6}", v).trim_end_matches('0').trim_end_matches('.').to_string()).collect::<Vec<_>>().join("、");
            if values.windows(2).any(|w| gain(w[0], w[1]) < 0.0) {
                return Err(format!("{param} 增大时 {path} 没有一路{word}：{}", shown()));
            }
            if gain(values[0], values[values.len() - 1]) <= 0.0 {
                return Err(format!("{param} 从头到尾 {path} 没有变：{}", shown()));
            }
            Ok(())
        }
    }
}

/// 同样的问题并成一条，说在哪几处；列满了的只数个数
#[derive(Default)]
struct Pile {
    list: Vec<(Problem, String, usize)>,
    more: usize,
}

impl Pile {
    fn add(&mut self, problem: Problem, place: &str) {
        let full = self.list.len() >= MOST;
        match self.list.iter_mut().find(|(p, ..)| *p == problem) {
            Some((_, _, n)) => *n += 1,
            None if !full => self.list.push((problem, place.into(), 1)),
            None => self.more += 1,
        }
    }

    fn pour(self, problems: &mut Vec<Problem>) -> usize {
        problems.extend(self.list.into_iter().map(|(mut problem, place, n)| {
            match (place.as_str(), n) {
                ("", _) => {}
                (_, 1) => problem.message.push_str(&format!("（{place}）")),
                _ => problem.message.push_str(&format!("（{place} 等 {n} 处）")),
            }
            problem
        }));
        self.more
    }
}

/// 全跑完以后：底线、步骤的标记、画布里的交互、参数有没有用。交回还有几处没列
fn verdict(spec: &Spec, layout: &Layout<'_>, seens: &Seens, problems: &mut Vec<Problem>, notices: &mut Vec<String>) -> usize {
    for j in &layout.judged {
        let seen: Option<Vec<&Seen>> = j.looks.iter().map(|l| at(seens, *l)).collect();
        // 没跑成的已经报过了
        let Some(seen) = seen else { continue };
        if let Err(why) = judge(j.case, &seen) {
            let place = match (j.case.round, j.case.step) {
                (Some(n), _) => format!("，第 {n} 轮"),
                (_, Some(n)) => format!("，第 {} 步", n + 1),
                _ => String::new(),
            };
            problems.push(Problem::spec(format!("{}「{}」不成立（{}{place}）：{why}", j.at, j.rule, say_values(&j.case.values))));
        }
    }
    for (i, look) in layout.steps.iter().enumerate() {
        let Some(seen) = at(seens, *look) else { continue };
        for mark in spec.steps[i].marks.iter().filter(|m| !seen.marks.contains(m)) {
            problems.push(Problem::spec(format!("steps.{i}.marks：这一步的画面里没有 data-mark=\"{mark}\"")));
        }
    }
    let mut pile = Pile::default();
    for (shot, seen) in seens.iter().enumerate().flat_map(|(i, s)| s.iter().flatten().map(move |s| (i, s))) {
        let why = &layout.plan.why[shot];
        for (param, value) in &seen.sets {
            let bad = match spec.param(param) {
                None => Some("没有这个参数".to_string()),
                Some(p) => p.accept_text(value).err(),
            };
            if let Some(bad) = bad {
                pile.add(Problem::canvas(0, format!("data-set=\"{param}={value}\"：{bad}")), why);
            }
        }
        for param in seen.drags.iter().filter(|p| spec.param(p).and_then(|p| p.range()).is_none()) {
            pile.add(Problem::canvas(0, format!("data-drag 的「{param}」不是 slider 或 stepper 参数")), why);
        }
    }
    let more = pile.pour(problems);

    let (mut still, mut covered) = (Vec::new(), Vec::new());
    for trial in &layout.trials {
        if trial.groups.is_empty() {
            covered.push(trial.param.as_str());
            continue;
        }
        let pictures: Option<Vec<Vec<&str>>> = trial.groups.iter()
            .map(|g| g.iter().map(|l| at(seens, *l).map(|s| s.picture.as_str())).collect()).collect();
        let Some(pictures) = pictures else { return more };
        if pictures.iter().all(|g| g.windows(2).all(|w| w[0] == w[1])) {
            still.push(trial.param.as_str());
        }
    }
    if still.len() + covered.len() == spec.params.len() {
        problems.push(Problem::canvas(0, "调哪个参数画面都不变：实验要有和参数联动的东西"));
    } else {
        notices.extend(covered.iter().map(|p| format!("参数 {p} 每一步都被盖住，调它没有用")));
        notices.extend(still.iter().map(|p| format!("试过的几个取值里，参数 {p} 没有改变画面")));
    }
    more
}

// ---------------- 起子进程 ----------------

/// 结束并收走子进程，哪条路出去都一样
struct Kid(Child);

impl Drop for Kid {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn command() -> Result<Command, Refused> {
    let exe = std::env::current_exe().map_err(|e| Refused::Failed(format!("找不到检查器：{e}")))?;
    let mut command = Command::new(exe);
    // 测试里可执行文件是测试程序：让它重跑自己的那一条
    #[cfg(test)]
    command.args(["--exact", "lab::child::entry", "--ignored", "--nocapture", "--test-threads=1"]);
    #[cfg(not(test))]
    command.arg("--lab-check");
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    Ok(command)
}

/// 占一个位置（文件锁，进程没了自动放）
fn slot(data: &Path, cancel: &AtomicBool) -> Result<File, Refused> {
    use std::os::unix::fs::OpenOptionsExt;
    let dir = data.join("lab");
    let failed = |e: std::io::Error| Refused::Failed(format!("占不到检查的位置：{e}"));
    std::fs::create_dir_all(&dir).map_err(failed)?;
    let files = (0..SLOTS).map(|i| {
        OpenOptions::new().create(true).truncate(false).write(true).custom_flags(libc::O_NOFOLLOW).open(dir.join(format!("slot-{i}.lock")))
    }).collect::<Result<Vec<_>, _>>().map_err(failed)?;
    let since = Instant::now();
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(Refused::Stopped);
        }
        for file in &files {
            // 描述符在调用期间有效；关闭时锁自动放开。
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
                return file.try_clone().map_err(failed);
            }
        }
        if since.elapsed() > QUEUE {
            return Err(Refused::Busy);
        }
        std::thread::sleep(TICK);
    }
}

/// 进程的物理占用（活动监视器里的「内存」）；读不到是 None
pub(super) fn footprint(pid: u32) -> Option<u64> {
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    // 结构和 RUSAGE_INFO_V4 对应，指针在调用期间有效。
    let code = unsafe { libc::proc_pid_rusage(pid as i32, libc::RUSAGE_INFO_V4, (&raw mut info).cast()) };
    (code == 0).then_some(info.ri_phys_footprint)
}

/// 跑到哪停的
enum Ended {
    Whole,
    /// 停在哪个用例（`None`：还在载入），怎么停的
    Cut(Option<usize>, String),
}

struct Ran {
    seens: Seens,
    wrong: Vec<(Option<usize>, Wrong)>,
    ended: Ended,
}

/// 一行行读，带着记号却看不懂的、太长的说一声 `None`
fn listen(output: impl Read, token: &str, tx: &mpsc::Sender<Option<Said>>) {
    let mut output = BufReader::new(output);
    let mut total = 0;
    let mut line = Vec::new();
    loop {
        line.clear();
        match output.by_ref().take(LINE).read_until(b'\n', &mut line) {
            Ok(n) if n > 0 && line.last() == Some(&b'\n') => total += n,
            Ok(n) if n as u64 == LINE => total = usize::MAX,
            _ => return,
        }
        let full = total > OUTPUT;
        let said = if full { None } else {
            let Some((_, said)) = std::str::from_utf8(&line).ok().and_then(|l| l.split_once(token)) else { continue };
            serde_json::from_str(said).ok()
        };
        if tx.send(said).is_err() || full {
            return;
        }
    }
}

fn run(data: &Path, job: &Job, cancel: &AtomicBool) -> Result<Ran, Refused> {
    let _slot = slot(data, cancel)?;
    let mut line = serde_json::to_string(job).map_err(|e| Refused::Failed(e.to_string()))?;
    line.push('\n');
    let failed = |e: std::io::Error| Refused::Failed(format!("检查器起不来：{e}"));
    let mut kid = Kid(command()?.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound { Refused::Outdated } else { failed(e) }
    })?);
    let (mut input, output) = kid.0.stdin.take().zip(kid.0.stdout.take()).ok_or_else(|| Refused::Failed("检查器的管道没接上".into()))?;
    // 写在另一条线程，写完不关：子进程靠它断开知道这边没了
    let (hold, held) = mpsc::channel::<()>();
    let writer = std::thread::spawn(move || {
        let _ = input.write_all(line.as_bytes()).and_then(|()| input.flush());
        let _ = held.recv();
    });
    let (tx, rx) = mpsc::channel();
    let token = job.token.clone();
    let reader = std::thread::spawn(move || listen(output, &token, &tx));

    let mut ran = Ran { seens: vec![None; job.shots.len()], wrong: Vec::new(), ended: Ended::Whole };
    let result = watch(&kid, job, &rx, cancel, &mut ran);
    drop(kid);
    drop(hold);
    let _ = (writer.join(), reader.join());
    result.map(|()| ran)
}

fn watch(kid: &Kid, job: &Job, rx: &mpsc::Receiver<Option<Said>>, cancel: &AtomicBool, ran: &mut Ran) -> Result<(), Refused> {
    let begun = Instant::now();
    let mut since = begun;
    let mut at: Option<Option<usize>> = None;
    loop {
        let said = rx.recv_timeout(TICK);
        if cancel.load(Ordering::SeqCst) {
            return Err(Refused::Stopped);
        }
        let said = match said {
            Ok(None) => return Err(Refused::Failed("检查器说的话看不懂".into())),
            Ok(Some(said)) => Ok(said),
            Err(e) => Err(e),
        };
        match said {
            Ok(Said::Ready { version }) if version != job.version => return Err(Refused::Outdated),
            Ok(Said::Ready { .. }) => {}
            Ok(Said::Start(which)) => {
                if which.is_some_and(|i| i >= job.shots.len()) {
                    return Err(Refused::Failed("检查器说的话对不上".into()));
                }
                (at, since) = (Some(which), Instant::now());
            }
            Ok(Said::Done { shot, seen, wrong }) => {
                let Some(place) = ran.seens.get_mut(shot) else {
                    return Err(Refused::Failed("检查器说的话对不上".into()));
                };
                // 第二遍只报和第一遍不一样的地方
                if wrong.is_empty() && !seen.is_empty() {
                    *place = Some(seen);
                }
                ran.wrong.extend(wrong.into_iter().map(|w| (Some(shot), w)));
            }
            Ok(Said::Broken(wrong)) => {
                ran.wrong.extend(wrong.into_iter().map(|w| (None, w)));
                return Ok(());
            }
            Ok(Said::End) => {
                // 每个用例要么报了问题，要么该看的都看到了；缺一处都不能当成过了
                let whole = job.shots.iter().enumerate().all(|(i, shot)| match &ran.seens[i] {
                    Some(seen) => seen.iter().map(|s| s.round).eq(shot.looks.iter().map(|l| l.round)),
                    None => ran.wrong.iter().any(|(at, _)| *at == Some(i)),
                });
                return if whole { Ok(()) } else { Err(Refused::Failed("检查器没有说全".into())) };
            }
            Err(RecvTimeoutError::Disconnected) => {
                let Some(at) = at else { return Err(Refused::Failed("检查器没起来就退了".into())) };
                ran.ended = Ended::Cut(at, "检查的进程崩了".into());
                return Ok(());
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        let why = match at {
            None if begun.elapsed() > HELLO => return Err(Refused::Failed("检查器没有回话".into())),
            None => continue,
            Some(_) if since.elapsed() > CASE => format!("跑了 {} 秒还没完，多半是死循环", CASE.as_secs()),
            Some(_) if begun.elapsed() > ALL => format!("全部用例 {} 秒没跑完，算得太慢", ALL.as_secs()),
            Some(_) if footprint(kid.0.id()).is_some_and(|m| m > MEMORY) => format!("内存超过 {} MB", MEMORY / 1024 / 1024),
            Some(_) => continue,
        };
        ran.ended = Ended::Cut(at.flatten(), why);
        return Ok(());
    }
}

/// 把一份实验从头查一遍
pub(super) fn check(data: &Path, spec: &Spec, canvas: &str, cancel: &AtomicBool) -> Result<Verdict, Refused> {
    let mut layout = layout(spec);
    let turns: u32 = layout.plan.shots.iter().filter_map(|s| s.looks.last()).map(|l| l.round).sum();
    if turns > TURNS {
        let problem = Problem::spec(format!("全部用例合起来要推 {turns} 轮，最多 {TURNS}：把 rounds 调小，或者少写几个扫参数的用例"));
        return Ok(Verdict { report: Report { problems: vec![problem], notices: Vec::new() }, settled: true });
    }
    let job = Job {
        version: version().into(),
        token: crate::common::new_uid().map_err(Refused::Failed)?,
        canvas: canvas.into(),
        seed: spec.seed,
        rounds: spec.kind == Kind::Rounds,
        shots: std::mem::take(&mut layout.plan.shots),
    };
    let ran = run(data, &job, cancel)?;
    let mut pile = Pile::default();
    for (shot, wrong) in ran.wrong {
        let problem = Problem::canvas(wrong.line, wrong.message);
        match shot {
            Some(i) => pile.add(problem, &layout.plan.why[i]),
            None => pile.add(problem, ""),
        }
    }
    let mut problems = Vec::new();
    let mut more = pile.pour(&mut problems);
    let mut notices = super::spec::notices(spec);
    let settled = matches!(ran.ended, Ended::Whole);
    match ran.ended {
        Ended::Cut(at, why) => {
            let place = at.map_or("载入 canvas.js 时".to_string(), |i| format!("停在：{}", layout.plan.why[i]));
            problems.push(Problem::canvas(0, format!("{why}（{place}）")));
        }
        // 代码载不进来的不用再判
        Ended::Whole if ran.seens.iter().any(Option::is_some) => more += verdict(spec, &layout, &ran.seens, &mut problems, &mut notices),
        Ended::Whole => {}
    }
    more += problems.len().saturating_sub(MOST);
    problems.truncate(MOST);
    if more > 0 {
        problems.push(Problem { file: String::new(), line: 0, message: format!("还有 {more} 处没列") });
    }
    Ok(Verdict { report: Report { problems, notices }, settled })
}

/// 界面和子进程给 `draw` 的画面大小
pub(super) fn view(step: usize, round: u32) -> String {
    json!({ "width": 720, "height": 480, "step": step, "round": round }).to_string()
}
