//! 三份样例写得进、撤得回；不过的一个字都不落盘；两份是一对。检查器是真的子进程（测试程序重跑自己的 `child::entry`）

use std::path::PathBuf;
use std::time::Instant;

use serde_json::json;

use super::*;
use crate::db::tests::{TempDir, temp_dir};

macro_rules! sample {
    ($name:literal) => {
        ($name, include_str!(concat!("../../../src/lab/samples/", $name, "/spec.json")), include_str!(concat!("../../../src/lab/samples/", $name, "/canvas.js")))
    };
}
pub(crate) const SAMPLES: [(&str, &str, &str); 3] = [sample!("simpson-paradox"), sample!("bayes-update"), sample!("repeated-prisoner")];

static GO: AtomicBool = AtomicBool::new(false);
const WHO: (&str, &str) = ("claude-code", "claude-opus-5-6");

struct Home {
    _dir: TempDir,
    data: PathBuf,
    studio: Studio,
}

fn home(name: &str) -> Home {
    let dir = temp_dir(name);
    let data = dir.to_path_buf();
    let studio = Studio { root: data.join("Studio"), data: Some(data.clone()) };
    studio.ensure().unwrap();
    Home { _dir: dir, data, studio }
}

impl Home {
    fn write(&self, name: &str, spec: Option<&Value>, canvas: Option<&str>, rev: Option<&str>) -> Result<Written, LabError> {
        write(&self.data, || self.studio.clone(), &Draft { name, spec, canvas, rev }, WHO, &GO)
    }

    fn sample(&self, which: usize) -> Written {
        let (name, spec, canvas) = SAMPLES[which];
        self.write(name, Some(&serde_json::from_str(spec).unwrap()), Some(canvas), None).unwrap_or_else(|e| panic!("{name}：{e:#?}"))
    }

    fn file(&self, name: &str, file: &str) -> Option<String> {
        fs::read_to_string(self.studio.lab().join(name).join(file)).ok()
    }

    fn undo(&self, id: &Option<String>) -> Result<bool, String> {
        notes::log_undo(&self.data, &self.studio, id.as_deref().unwrap())
    }

    fn logged(&self) -> usize {
        notes::log_list(&self.studio, 100).unwrap().len()
    }
}

fn git() -> bool {
    crate::project::undo::git_for_tests()
}

fn spec_of(which: usize) -> Value {
    serde_json::from_str(SAMPLES[which].1).unwrap()
}

#[test]
fn samples_are_written_read_and_undone() {
    if !git() { return; }
    let home = home("lab-samples");
    for (i, (name, _, canvas)) in SAMPLES.iter().enumerate() {
        let done = home.sample(i);
        assert!(done.created && done.notices.is_empty(), "{:?}", done.notices);
        assert_eq!(done.changed, ["spec.json", "canvas.js"]);
        assert_eq!(home.file(name, "canvas.js").as_deref(), Some(*canvas));
        let spec: Value = serde_json::from_str(&home.file(name, "spec.json").unwrap()).unwrap();
        assert_eq!(spec["id"], done.id);
        let opened = read(&home.data, &home.studio, &name.to_uppercase(), &GO).unwrap();
        assert_eq!((opened.name.as_str(), &opened.rev), (*name, &done.rev));
        assert_eq!(opened.report, Ok(Report::default()));
        let row = notes::log_list(&home.studio, 1).unwrap().remove(0);
        assert_eq!((row.entry.kind.as_str(), row.entry.action.as_str(), row.can_undo), ("lab", "create", true));
        assert!(home.undo(&done.log_id).unwrap());
        assert_eq!(home.file(name, "spec.json").or(home.file(name, "canvas.js")), None);
        assert!(matches!(read(&home.data, &home.studio, name, &GO), Err(LabError::Missing)));
        // 撤完剩的空文件夹不挡着重建，编号是新的
        assert_ne!(home.sample(i).id, done.id);
    }
    assert_eq!(list(&home.studio).unwrap().iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["贝叶斯逐步更新", "重复囚徒困境", "辛普森悖论"]);
}

/// 调参样例改几处，交回列出的问题
fn refused(home: &Home, edit: impl FnOnce(&mut Value, &mut String)) -> String {
    let (mut spec, mut canvas) = (spec_of(0), SAMPLES[0].2.to_string());
    edit(&mut spec, &mut canvas);
    let rows = home.logged();
    let error = home.write("bad", Some(&spec), Some(&canvas), None).unwrap_err();
    assert!(!home.studio.lab().join("bad").exists());
    assert_eq!(home.logged(), rows);
    match error {
        LabError::NotPassed { report, .. } => report.problems.iter().map(|p| format!("{}:{} {}", p.file, p.line, p.message)).collect::<Vec<_>>().join("\n"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn bad_ones_are_sent_back_and_nothing_is_written() {
    let home = home("lab-refused");
    let expect = |said: String, parts: &[&str]| for part in parts {
        assert!(said.contains(part), "没提「{part}」：\n{said}");
    };
    // 不变量不过
    expect(refused(&home, |s, _| s["invariants"][1]["cases"][1]["value"] = json!(0.5)),
        &["spec.json:0 invariants.1.cases.1「默认占比下合计反过来」不成立（默认值）", "total.a 是 0.38", "约等于 0.5"]);
    // 抛错，带行号
    expect(refused(&home, |_, c| *c = c.replace("const depts =", "\nif (params.edge > 0.25) throw new Error(\"炸了\");\nconst depts =")),
        &["canvas.js:7 Error: 炸了（edge=0.3"]);
    // state 里有 NaN
    expect(refused(&home, |_, c| *c = c.replace("reversed: total.a", "odd: 0 / 0, reversed: total.a")), &["compute 交回的 state.odd 是 NaN"]);
    // SVG 带 script，写死的颜色
    expect(refused(&home, |_, c| *c = c.replace("\"</svg>\"", "\"<script>1</script></svg>\"").replace("\"var(--lab-2)\"", "\"#ff0000\"")),
        &["不收 <script>", "颜色只用 var(--lab-…)"]);
    // 语法错
    expect(refused(&home, |_, c| c.push_str("\nfunction (")), &["canvas.js:", "SyntaxError"]);
    // 缺函数、用了没有的东西
    expect(refused(&home, |_, c| *c = c.replace("function draw", "function sketch")), &["顶层没有函数 draw"]);
    expect(refused(&home, |_, c| *c = c.replace("function compute(params) {", "function compute(params) { const t = new Date();")), &["Date"]);
    expect(refused(&home, |_, c| *c = c.replace("function compute(params) {", "function compute(params) { return (() => {}).constructor('return 1')();")), &["constructor is not a function"]);
    // 记着上一次的
    expect(refused(&home, |_, c| *c = c.replace("function compute(params) {", "let n = 0;\nfunction compute(params) { n += 1;").replace("reversed: total.a", "n, reversed: total.a")),
        &["两次算的结果不一样"]);
    // 没有联动
    expect(refused(&home, |_, c| *c = c.replace("function draw(state, view) {", "function draw() { return '<svg viewBox=\"0 0 1 1\"/>';")), &["调哪个参数画面都不变"]);
    // 点了没有的参数
    expect(refused(&home, |_, c| *c = c.replace("data-drag=\"${id} x", "data-drag=\"nobody x")), &["「nobody」不是 slider"]);
    // 声明不合规的，不起检查器也列全
    expect(refused(&home, |s, _| { s["params"] = json!([]); s["goal"] = json!(""); }), &["params：有 0 个", "goal：是空的"]);
}

/// 差一点就会当成过了的
#[test]
fn near_misses_are_caught() {
    let home = home("lab-near");
    let with_paint = |c: &mut String, body: &str| c.push_str(&format!("\n{body}"));
    let state = |c: &mut String, more: &str| *c = c.replace("return { depts,", &format!("return {{ {more}, depts,"));
    let case = |s: &mut Value, case: Value| s["invariants"][0]["cases"][0] = case;
    let expect = |said: String, part: &str| assert!(said.contains(part), "没提「{part}」：\n{said}");
    // 各自合规、加起来溢出
    expect(refused(&home, |s, c| { state(c, "big: [1e308, 1e308]"); case(s, json!({ "path": "big", "op": "sum", "value": 1 })); }), "合计大得算不出");
    // 只在很后面不一样的字
    expect(refused(&home, |s, c| {
        state(c, "one: 'a'.repeat(300) + 'x', two: 'a'.repeat(300) + 'y'");
        case(s, json!({ "path": "one", "op": "eq", "than": "two" }));
    }), "要等于的那个");
    // 大数上真的降了
    expect(refused(&home, |s, c| {
        state(c, "far: 1e12 - 500 * params.edge");
        case(s, json!({ "path": "far", "op": "rises", "param": "edge" }));
    }), "没有一路升");
    // 核对时一个样、写出去另一个样
    expect(refused(&home, |_, c| state(c, "get odd() { return 1; }")), "state.odd 是 getter");
    expect(refused(&home, |_, c| state(c, "odd: { toJSON() { return 1; } }")), "带着 toJSON");
    // 真画布会抛的、抛了也没人知道的
    expect(refused(&home, |_, c| with_paint(c, "function paint(ctx) { ctx.arc(1, 1, -1, 0, 6); }")), "半径是 -1");
    expect(refused(&home, |_, c| with_paint(c, "function paint(ctx) { ctx.fillRect(1, 2); }")), "收到 2 个参数，要 4 个");
    expect(refused(&home, |_, c| with_paint(c, "async function paint() { throw new Error('没人听见'); }")), "paint 不能是异步的");
    expect(refused(&home, |_, c| with_paint(c, "function paint(ctx) { ctx.globalAlpha = 0.5; ctx.save(); ctx.globalAlpha = 0.1; ctx.restore(); throw new Error(`${ctx.globalAlpha} ${ctx.lineWidth}`); }")), "Error: 0.5 1");
    // 一大堆不一样的问题只列前面的
    let said = refused(&home, |_, c| *c = c.replace("\"</svg>\"", "Array.from({ length: 3000 }, (_, i) => `<g data-set=\"p${i}=${params0()}\"/>`).join('') + \"</svg>\"").replace("function draw(", "const params0 = () => 1;\nfunction draw("));
    assert!(said.lines().count() == 31 && said.contains("处没列"), "{said}");
}

/// 手写的没有编号：第一次经工具改的时候补上
#[test]
fn a_hand_written_lab_gets_its_id() {
    if !git() { return; }
    let home = home("lab-hand");
    let dir = home.studio.lab().join("hand");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("spec.json"), SAMPLES[0].1).unwrap();
    fs::write(dir.join("canvas.js"), SAMPLES[0].2).unwrap();
    let rev = read(&home.data, &home.studio, "hand", &GO).unwrap().rev;
    let done = home.write("hand", None, Some(&format!("{}\n", SAMPLES[0].2)), Some(&rev)).unwrap();
    assert_eq!(done.changed, ["spec.json", "canvas.js"]);
    let spec: Value = serde_json::from_str(&home.file("hand", "spec.json").unwrap()).unwrap();
    assert!(crate::common::is_uid(&done.id) && spec["id"] == done.id);
}

#[test]
fn an_endless_loop_is_killed_and_told() {
    let home = home("lab-loop");
    let begun = Instant::now();
    let said = refused(&home, |_, c| *c = c.replace("function compute(params) {", "function compute(params) { while (params.edge > 0.25) {}"));
    assert!(said.contains("多半是死循环") && said.contains("停在：edge=0.3"), "{said}");
    assert!(begun.elapsed().as_secs() < 10, "{:?}", begun.elapsed());
    // 没写成的都数着
    let error = home.write("bad", Some(&spec_of(0)), Some("while (true) {}"), None).unwrap_err();
    assert!(matches!(&error, LabError::NotPassed { tries: 2, report } if report.problems[0].message.contains("载入 canvas.js 时")), "{error:?}");
}

#[test]
fn runaway_memory_is_killed() {
    let home = home("lab-memory");
    let said = refused(&home, |_, c| *c = c.replace("function compute(params) {", "function compute(params) { const all = []; while (true) all.push(new Float64Array(1 << 20).fill(1));"));
    assert!(said.contains("内存超过") || said.contains("崩了") || said.contains("memory"), "{said}");
}

#[test]
fn changing_one_file_leaves_the_other_alone() {
    if !git() { return; }
    let home = home("lab-one");
    let first = home.sample(0);
    let (name, canvas) = (SAMPLES[0].0, SAMPLES[0].2);
    let spec1 = home.file(name, "spec.json").unwrap();

    let mut spec = spec_of(0);
    spec["presets"][0]["label"] = json!("一样多");
    spec["id"] = json!("别的编号");
    let second = home.write(name, Some(&spec), None, Some(&first.rev)).unwrap();
    assert_eq!((second.changed.as_slice(), &second.id), (["spec.json"].as_slice(), &first.id));
    assert_eq!(home.file(name, "canvas.js").as_deref(), Some(canvas));
    let spec2 = home.file(name, "spec.json").unwrap();

    // 一样的再交一次：不写、不记日志
    let rows = home.logged();
    let same = home.write(name, Some(&spec), Some(canvas), Some(&second.rev)).unwrap();
    assert!(same.changed.is_empty() && same.log_id.is_none() && same.rev == second.rev);
    assert_eq!(home.logged(), rows);

    let canvas3 = canvas.replace("rx=\"3\"", "rx=\"5\"");
    let third = home.write(name, None, Some(&canvas3), Some(&second.rev)).unwrap();
    assert_eq!(third.changed, ["canvas.js"]);
    assert_eq!(home.file(name, "spec.json").as_deref(), Some(spec2.as_str()));

    // 后来又改过：不许只撤前面那一回，拼不出没查过的一对
    assert!(home.undo(&second.log_id).unwrap_err().contains("后来又改过"));
    assert!(home.undo(&third.log_id).unwrap());
    assert_eq!(home.file(name, "canvas.js").as_deref(), Some(canvas));
    assert!(home.undo(&second.log_id).unwrap());
    assert_eq!((home.file(name, "spec.json"), home.file(name, "canvas.js").as_deref()), (Some(spec1), Some(canvas)));
}

#[test]
fn revs_guard_every_change() {
    if !git() { return; }
    let home = home("lab-rev");
    let done = home.sample(0);
    let name = SAMPLES[0].0;
    let spec = spec_of(0);
    assert!(matches!(home.write(name, Some(&spec), Some("x"), None), Err(LabError::Taken(_))));
    assert!(matches!(home.write(name, Some(&spec), None, Some("0123456789abcdef")), Err(LabError::Stale)));
    assert!(matches!(home.write("nobody", Some(&spec), Some("x"), Some(&done.rev)), Err(LabError::Missing)));
    assert!(matches!(home.write("new-one", Some(&spec), None, None), Err(LabError::Invalid(_))));
    for bad in ["实验", "../x", "a/b", "", " a", "a "] {
        assert!(matches!(home.write(bad, Some(&spec), Some("x"), None), Err(LabError::Invalid(_))), "{bad}");
    }
    // 内容一样的另一个实验，rev 不通用
    let twin = home.write("twin", Some(&spec), Some(SAMPLES[0].2), None).unwrap();
    assert_ne!(twin.rev, done.rev);
}

/// 检查的工夫里、拍完快照以后，别的进程改了随便哪一份：都不盖掉
#[test]
fn outside_changes_are_never_overwritten() {
    if !git() { return; }
    let home = home("lab-race");
    let done = home.sample(0);
    let name = SAMPLES[0].0;
    let dir = home.studio.lab().join(name);
    let mut spec = spec_of(0);
    spec["goal"] = json!("换一句");
    for file in ["spec.json", "canvas.js"] {
        let before = home.file(name, file).unwrap();
        let theirs = format!("{before}\n");
        let (path, text) = (dir.join(file), theirs.clone());
        let hook: Box<dyn FnOnce()> = Box::new(move || fs::write(path, text).unwrap());
        notes::AFTER_SNAPSHOT.with(|h| *h.borrow_mut() = Some(hook));
        let rows = home.logged();
        assert!(matches!(home.write(name, Some(&spec), None, Some(&done.rev)), Err(LabError::Stale)), "{file}");
        assert_eq!(home.file(name, file), Some(theirs), "{file}");
        assert_eq!(home.logged(), rows);
        fs::write(dir.join(file), before).unwrap();
    }
    // 检查的工夫里
    let (path, calls) = (dir.join("canvas.js"), std::cell::Cell::new(0));
    let studio = || {
        calls.set(calls.get() + 1);
        if calls.get() == 2 { fs::write(&path, "// 他们的").unwrap(); }
        home.studio.clone()
    };
    let draft = Draft { name, spec: Some(&spec), canvas: None, rev: Some(&done.rev) };
    assert!(matches!(write(&home.data, studio, &draft, WHO, &GO), Err(LabError::Stale)));
    assert_eq!(home.file(name, "canvas.js").as_deref(), Some("// 他们的"));
}

/// 直接写文件绕过去的：放什么假记录都没用，打开时照样查
#[test]
fn forged_results_beside_the_files_do_nothing() {
    let home = home("lab-forged");
    let dir = home.studio.lab().join("forged");
    fs::create_dir_all(&dir).unwrap();
    let ok = serde_json::to_string(&Report::default()).unwrap();
    for fake in ["check.json", "checks.json", ".check"] {
        fs::write(dir.join(fake), &ok).unwrap();
    }
    fs::write(dir.join("spec.json"), SAMPLES[0].1).unwrap();
    fs::write(dir.join("canvas.js"), SAMPLES[0].2.replace("total.a < total.b - 1e-9", "true")).unwrap();
    let opened = read(&home.data, &home.studio, "forged", &GO).unwrap();
    assert!(opened.report.unwrap().problems[0].message.contains("reversed 是 true"));
    // 坏的也读得出来，好修
    fs::write(dir.join("spec.json"), "{").unwrap();
    let opened = read(&home.data, &home.studio, "forged", &GO).unwrap();
    assert_eq!(opened.spec.as_deref(), Some("{"));
    assert!(opened.report.unwrap().problems[0].message.contains("JSON"));
}

#[test]
fn a_known_pair_is_not_run_again() {
    let home = home("lab-record");
    let dir = home.studio.lab().join("kept");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("spec.json"), SAMPLES[0].1).unwrap();
    fs::write(dir.join("canvas.js"), SAMPLES[0].2).unwrap();
    let ask = || read(&home.data, &home.studio, "kept", &GO).unwrap().report;
    assert_eq!(ask(), Ok(Report::default()));
    let records = || fs::read_dir(home.data.join("lab/checks")).unwrap().count();
    assert_eq!(records(), 1);
    // 记录在，就照记录说
    let record = fs::read_dir(home.data.join("lab/checks")).unwrap().next().unwrap().unwrap().path();
    fs::write(&record, serde_json::to_vec(&Report { notices: vec!["记着的".into()], ..Default::default() }).unwrap()).unwrap();
    assert_eq!(ask().unwrap().notices, ["记着的"]);
    fs::write(dir.join("canvas.js"), format!("{}\n", SAMPLES[0].2)).unwrap();
    assert_eq!(ask(), Ok(Report::default()));
    assert_eq!(records(), 2);
}

#[test]
fn stopping_ends_the_check() {
    let home = home("lab-stop");
    let stop = AtomicBool::new(true);
    let draft = Draft { name: "stop", spec: Some(&spec_of(0)), canvas: Some(SAMPLES[0].2), rev: None };
    assert!(matches!(write(&home.data, || home.studio.clone(), &draft, WHO, &stop), Err(LabError::Check(Refused::Stopped))));
    assert!(!home.studio.lab().join("stop").exists());
    // 有检查记录、不用再跑的，点了停一样不写
    let done = home.sample(0);
    let canvas = format!("{}\n", SAMPLES[0].2);
    let next = Draft { name: SAMPLES[0].0, spec: None, canvas: Some(&canvas), rev: Some(&done.rev) };
    let spec = home.file(SAMPLES[0].0, "spec.json").unwrap();
    assert!(examine(&home.data, &spec::parse(&spec).unwrap(), &spec, &canvas, &GO).unwrap().problems.is_empty());
    assert!(matches!(write(&home.data, || home.studio.clone(), &next, WHO, &stop), Err(LabError::Check(Refused::Stopped))));
    assert_eq!(home.file(SAMPLES[0].0, "canvas.js").as_deref(), Some(SAMPLES[0].2));
}
